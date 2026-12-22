#!/usr/bin/env python3
"""Deterministic ALR benchmark driver (stdlib only).

Copies a template registry, launches ALR, drives a fixed input sequence,
records still/motion frame-trace slices, samples per-thread CPU, and prints
one JSON summary to stdout. See report/REPORT.md / --help for usage.
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import struct
import subprocess
import sys
import threading
import time
import unittest
from typing import Dict, List, Optional, Sequence, Tuple

NS_PER_SECOND = 1_000_000_000
INPUT_EVENT = struct.Struct(">BBHH")  # type, reserved/pad? no: '>BBHH' = u8,u8,u16,u16
# Per task: "big-endian struct '>BBHH' events ... (type 2 move, 0 down, 1 up, u16 x,y)"
# That is 6 bytes: type(u8), flags(u8), x(u16), y(u16).

RECORD_ENV = {"ALR_QEMU_ARGS", "ALR_FRAME_SIZE", "ALR_DISPLAY_REFRESH", "ALR_WINDOW_PACE",
              "ALR_VK_BATCH_IO", "ALR_VK_CACHE_COPY_CB", "ALR_VK_DIRECT_PACK", "ALR_VK_SIGNAL_ONLY", "ALR_VK_PROFILE", "ALR_MEMORY_MIB", "ALR_HOST_VULKAN"}

DEFAULT_PACKAGE = "com.torchclient.game"


def eprint(msg: str) -> None:
    print(msg, file=sys.stderr, flush=True)


# ---------- trace/stats (same math as alr-frame-trace.py) ----------

def parse_timestamps(data: bytes) -> Tuple[List[int], int]:
    """Return (timestamps, trailing_incomplete_bytes)."""
    complete = len(data) - (len(data) % 8)
    timestamps = [v[0] for v in struct.iter_unpack(">Q", data[:complete])]
    return timestamps, len(data) - complete


def percentile(values: Sequence[float], pct: float) -> Optional[float]:
    """Linear-interpolated percentile; values must already be sorted."""
    if not values:
        return None
    if len(values) == 1:
        return float(values[0])
    pct = max(0.0, min(100.0, float(pct)))
    pos = (len(values) - 1) * pct / 100.0
    lo = int(pos)
    hi = min(lo + 1, len(values) - 1)
    frac = pos - lo
    return float(values[lo] + (values[hi] - values[lo]) * frac)


def summarize_timestamps(timestamps: Sequence[int]) -> Dict[str, object]:
    """Pure summary of frame timestamps (ns). Uses same math as alr-frame-trace.py."""
    total = len(timestamps)
    deltas = [b - a for a, b in zip(timestamps, timestamps[1:]) if b > a]
    fps_values = sorted(NS_PER_SECOND / d for d in deltas)
    ms_values = sorted(d / 1_000_000.0 for d in deltas)
    total_duration_ns = max(0, timestamps[-1] - timestamps[0]) if total > 1 else 0
    return {
        "samples": total,
        "duration_ns": total_duration_ns,
        "duration_seconds": total_duration_ns / NS_PER_SECOND,
        "fps": (len(deltas) * NS_PER_SECOND / sum(deltas)) if deltas and sum(deltas) > 0 else 0.0,
        "frame_ms_p50": percentile(ms_values, 50),
        "frame_ms_p95": percentile(ms_values, 95),
        "frame_ms_p99": percentile(ms_values, 99),
        "fps_median": percentile(fps_values, 50),
        "fps_p95": percentile(fps_values, 5),  # low fps = bad tail
        "fps_p99": percentile(fps_values, 1),
    }


def summarize_trace_bytes(data: bytes) -> Dict[str, object]:
    timestamps, trailing = parse_timestamps(data)
    result = summarize_timestamps(timestamps)
    result["trailing_incomplete_bytes"] = trailing
    return result


# ---------- process / fs helpers ----------

def monotonic() -> float:
    return time.monotonic()


def ensure_out_dir(out: str) -> str:
    out = os.path.abspath(out)
    if os.path.lexists(out):
        raise SystemExit(f"error: OUT already exists: {out}")
    os.makedirs(out, exist_ok=False)
    return out


def validate_package(package: str) -> str:
    """Validate an Android package name so it cannot escape the registry."""
    if not isinstance(package, str) or not package:
        raise SystemExit(f"error: invalid package: {package!r}")
    if package.startswith(".") or package.endswith("."):
        raise SystemExit(f"error: invalid package: {package!r}")
    for comp in package.split("."):
        if not comp or comp in (".", ".."):
            raise SystemExit(f"error: invalid package: {package!r}")
        if any(sep in comp for sep in (os.sep, os.altsep or os.sep, "/", "\\", "\x00")):
            raise SystemExit(f"error: invalid package: {package!r}")
    return package


def validate_env_overrides(extra_env: Dict[str, str]) -> None:
    """ALR_ROOT is managed by the driver from --out; --set cannot override it."""
    if "ALR_ROOT" in extra_env:
        raise SystemExit("error: --set ALR_ROOT is not allowed; the registry root is chosen by --out")


def _contained_join(root: str, *parts: str) -> str:
    root_abs = os.path.abspath(root)
    joined = os.path.join(root_abs, *parts)
    root_real = os.path.realpath(root_abs)
    real = os.path.realpath(joined)
    try:
        common = os.path.commonpath([root_real, real])
    except ValueError:
        common = None
    if common != root_real:
        raise SystemExit(f"error: path escapes registry: {joined}")
    return joined


def package_latest_log_path(out_registry: str, package: str) -> str:
    validate_package(package)
    return _contained_join(
        out_registry,
        "apps", package, "data", "external", "Android", "data", package,
        "files", "logs", "latest.log",
    )


def validate_registry_tree(root: str) -> None:
    # Logs, locks and caches can be written outside apps/<pkg>/data too.
    def fail(error):
        raise error
    for directory, dirs, files in os.walk(root, onerror=fail, followlinks=False):
        for name in dirs + files:
            path = os.path.join(directory, name)
            if os.path.islink(path):
                raise SystemExit(f"error: registry contains a symlink: {path}")


def remove_stale_log(out_registry: str, package: str) -> str:
    path = package_latest_log_path(out_registry, package)
    if os.path.islink(path):
        raise SystemExit(f"error: writable log path is a symlink: {path}")
    if os.path.lexists(path):
        os.unlink(path)
    return path


def copy_template_registry(template: str, out_registry: str,
                           package: Optional[str] = None) -> None:
    template = os.path.abspath(template)
    if not os.path.isdir(template):
        raise SystemExit(f"error: template registry not found: {template}")
    if package is not None:
        validate_package(package)
    template = os.path.realpath(template)
    if os.path.commonpath([template, os.path.realpath(out_registry)]) == template:
        raise SystemExit("error: registry copy must be outside template")
    validate_registry_tree(template)
    # Copytree; never modify template.
    shutil.copytree(template, out_registry, symlinks=True)
    validate_registry_tree(out_registry)


def parse_frame_dir_from_log(log_path: str) -> Optional[str]:
    marker = "alr: frame directory "
    try:
        with open(log_path, "r", encoding="utf-8", errors="replace") as fh:
            for line in fh:
                idx = line.find(marker)
                if idx >= 0:
                    value = line[idx + len(marker):].strip()
                    if value:
                        return value
    except FileNotFoundError:
        return None
    return None


def wait_for_frame_dir(log_path: str, timeout_s: float) -> str:
    deadline = monotonic() + timeout_s
    while monotonic() < deadline:
        frame_dir = parse_frame_dir_from_log(log_path)
        if frame_dir:
            return frame_dir
        time.sleep(0.25)
    raise TimeoutError(f"frame directory not found in {log_path} within {timeout_s}s")


def count_trace_records(trace_path: str) -> int:
    try:
        size = os.path.getsize(trace_path)
    except FileNotFoundError:
        return 0
    return size // 8


def wait_for_trace_records(trace_path: str, min_records: int, timeout_s: float) -> None:
    deadline = monotonic() + timeout_s
    while monotonic() < deadline:
        if count_trace_records(trace_path) >= min_records:
            return
        time.sleep(0.25)
    raise TimeoutError(
        f"trace {trace_path} did not reach {min_records} records within {timeout_s}s "
        f"(have {count_trace_records(trace_path)})"
    )


def read_file_text(path: str) -> str:
    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        return fh.read()


def wait_for_log_contains(path: str, needle: str, timeout_s: float) -> None:
    deadline = monotonic() + timeout_s
    last_err = None
    while monotonic() < deadline:
        try:
            text = read_file_text(path)
            if needle in text:
                return
            last_err = None
        except FileNotFoundError as exc:
            last_err = exc
        time.sleep(0.5)
    if last_err:
        raise TimeoutError(f"log {path} not found within {timeout_s}s")
    raise TimeoutError(f"{needle!r} not found in {path} within {timeout_s}s")


# ---------- input ----------

def write_event(path: str, ev_type: int, x: int, y: int) -> None:
    # 6-byte record: kind=2 (touch), action=ev_type (0 down, 1 up, 2 move), x, y.
    data = INPUT_EVENT.pack(2, ev_type & 0xFF, x & 0xFFFF, y & 0xFFFF)
    # Append atomically-ish; open/close per write to avoid buffering issues.
    fd = os.open(path, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o666)
    try:
        os.write(fd, data)
    finally:
        os.close(fd)


def tap(path: str, x: int, y: int, hold_s: float = 0.09) -> None:
    write_event(path, 0, x, y)  # down
    time.sleep(hold_s)
    write_event(path, 1, x, y)  # up


def swipe(path: str, x_start: int, y: int, direction: int, moves: int = 50,
          step_px: int = 6, interval_s: float = 0.018) -> None:
    # direction: +1 for increasing x, -1 for decreasing
    x = x_start
    write_event(path, 0, x, y)
    for i in range(moves):
        x = x_start + direction * step_px * (i + 1)
        write_event(path, 2, x, y)
        time.sleep(interval_s)
    write_event(path, 1, x, y)


def run_input_sequence(frame_dir: str, package: str, out_registry: str) -> None:
    input_path = os.path.join(frame_dir, "input.events")
    # Ensure file exists; producer/consumer expects it in frame dir.
    if not os.path.exists(input_path):
        # Create empty; some runtimes create it, but we must not block.
        fd = os.open(input_path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o666)
        os.close(fd)
    eprint("input: tap (960,328)")
    tap(input_path, 960, 328, hold_s=0.09)
    eprint("input: wait 1s before second tap")
    time.sleep(1.0)
    eprint("input: tap (840,66)")
    tap(input_path, 840, 66, hold_s=0.09)

    latest_log = os.path.join(
        out_registry,
        "apps", package, "data/external/Android/data", package, "files/logs/latest.log",
    )
    eprint(f"input: waiting for PlayerLoaded sent in {latest_log}")
    wait_for_log_contains(latest_log, "PlayerLoaded sent", 60.0)
    eprint("input: PlayerLoaded sent observed")


def run_motion_phase(frame_dir: str, duration_s: float = 12.0) -> Dict[str, object]:
    """Run deterministic swipes for duration_s. Returns metadata."""
    input_path = os.path.join(frame_dir, "input.events")
    start = monotonic()
    swipes = 0
    # 12 swipes alternating x=1300/1600 at y=515
    # each swipe: 50 move events every 18 ms moving 6 px per event in swipe direction,
    # then release and 90 ms pause.
    # We'll do exactly 12 swipes (or as specified) within phase; spec says "12 swipes..."
    for i in range(12):
        x_start = 1300 if (i % 2 == 0) else 1600
        # swipe direction: move toward other side to create motion.
        direction = 1 if x_start == 1300 else -1
        eprint(f"motion: swipe {i+1}/12 start_x={x_start} dir={direction:+d}")
        swipe(input_path, x_start, 515, direction=direction, moves=50, step_px=6, interval_s=0.018)
        swipes += 1
        time.sleep(0.090)
    elapsed = monotonic() - start
    # If we finished early (we should be close to ~12s), wait remaining to make phase duration stable.
    remaining = duration_s - elapsed
    if remaining > 0:
        eprint(f"motion: padding {remaining:.3f}s to reach {duration_s}s phase")
        time.sleep(remaining)
    return {
        "swipes": swipes,
        "moves_per_swipe": 50,
        "move_interval_s": 0.018,
        "step_px": 6,
        "pause_s": 0.090,
        "planned_duration_s": duration_s,
        "actual_duration_s": monotonic() - start,
    }


# ---------- CPU sampling ----------

def _read_proc_stat(path: str) -> Optional[Tuple[str, int, int]]:
    """Return (comm, utime_ticks, stime_ticks) or None."""
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as fh:
            data = fh.read()
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError):
        return None
    # Format: pid (comm with spaces) state ... utime stime ...
    # Find last ')' to handle comm safely.
    rparen = data.rfind(")")
    if rparen < 0:
        return None
    comm = data[data.find("(") + 1:rparen]
    rest = data[rparen + 2:].split()
    # rest[0]=state, rest[11]=utime (field 14), rest[12]=stime (field 15) in 1-based after pid
    # In /proc/pid/stat: 1 pid,2 comm,3 state,4 ppid,...,14 utime,15 stime => indices 11,12 in rest
    if len(rest) < 13:
        return None
    try:
        utime = int(rest[11])
        stime = int(rest[12])
    except ValueError:
        return None
    return comm, utime, stime


def _proc_comm(pid: str) -> Optional[str]:
    try:
        with open(f"/proc/{pid}/comm", "r", encoding="utf-8", errors="replace") as fh:
            return fh.read().strip()
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError):
        return None


def _matches_target(name: str, extra_names: Sequence[str]) -> bool:
    targets = {"qemu-aarch64", "alr-vk-host", "alr"}
    targets.update(extra_names)
    if name in targets:
        return True
    # also allow prefix/suffix matches for qemu variants
    for t in targets:
        if t and t in name:
            return True
    return False


def discover_target_threads(extra_names: Sequence[str] = ()) -> Dict[str, Dict[str, object]]:
    """Return mapping tid -> info for matching processes/threads."""
    found: Dict[str, Dict[str, object]] = {}
    try:
        pids = [p for p in os.listdir("/proc") if p.isdigit()]
    except OSError:
        return found
    for pid in pids:
        pid_comm = _proc_comm(pid)
        # Check process comm and also task comms; include if any task matches.
        task_dir = f"/proc/{pid}/task"
        try:
            tids = [t for t in os.listdir(task_dir) if t.isdigit()]
        except (FileNotFoundError, PermissionError, OSError):
            continue
        # Determine if this process is relevant
        proc_relevant = bool(pid_comm and _matches_target(pid_comm, extra_names))
        for tid in tids:
            tcomm = _proc_comm_tid(pid, tid)
            if tcomm is None:
                continue
            relevant = proc_relevant or _matches_target(tcomm, extra_names)
            # Also include threads of a relevant process (so we see all threads in qemu/alr-vk-host)
            if not relevant:
                continue
            found[tid] = {
                "pid": int(pid),
                "tid": int(tid),
                "pid_comm": pid_comm,
                "comm": tcomm,
            }
        # If process was relevant but we didn't catch via task comms (race), include all tasks.
        if proc_relevant:
            for tid in tids:
                if tid in found:
                    continue
                tcomm = _proc_comm_tid(pid, tid)
                if tcomm is None:
                    continue
                found[tid] = {
                    "pid": int(pid),
                    "tid": int(tid),
                    "pid_comm": pid_comm,
                    "comm": tcomm,
                }
    return found


def _proc_comm_tid(pid: str, tid: str) -> Optional[str]:
    try:
        with open(f"/proc/{pid}/task/{tid}/comm", "r", encoding="utf-8", errors="replace") as fh:
            return fh.read().strip()
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError):
        return None


def snapshot_thread_times(tids: Sequence[str]) -> Dict[str, Tuple[int, int, str]]:
    """Return tid -> (utime, stime, comm)."""
    out: Dict[str, Tuple[int, int, str]] = {}
    for tid in tids:
        # find stat path - need pid; but tid may equal pid. Search by /proc/*/task/tid/stat
        # We can try direct: /proc/<tid>/task/<tid>/stat works when tid==pid; otherwise need pid.
        # Caller should pass (pid,tid) pairs; but keep simple: scan.
        pass
    return out


def snapshot_thread_times_for(found: Dict[str, Dict[str, object]]) -> Dict[str, Dict[str, object]]:
    out: Dict[str, Dict[str, object]] = {}
    for tid, info in found.items():
        pid = str(info["pid"])
        stat = _read_proc_stat(f"/proc/{pid}/task/{tid}/stat")
        if stat is None:
            continue
        comm, utime, stime = stat
        out[tid] = {
            "pid": info["pid"],
            "tid": info["tid"],
            "pid_comm": info.get("pid_comm"),
            "comm": comm or info.get("comm"),
            "utime_ticks": utime,
            "stime_ticks": stime,
            "total_ticks": utime + stime,
        }
    return out


class CpuSampler:
    """Samples per-thread CPU for matching processes during a phase."""

    def __init__(self, extra_names: Sequence[str] = (), interval_s: float = 0.5):
        self.extra_names = list(extra_names)
        self.interval_s = interval_s
        self._stop = threading.Event()
        self._thread: Optional[threading.Thread] = None
        self.samples: List[Dict[str, object]] = []
        self._lock = threading.Lock()
        self.hz = os.sysconf(os.sysconf_names.get("SC_CLK_TCK", "SC_CLK_TCK")) if hasattr(os, "sysconf") else 100
        # Fallback if sysconf not available in expected way
        try:
            self.hz = os.sysconf("SC_CLK_TCK")
        except Exception:
            self.hz = 100

    def start(self) -> None:
        self._stop.clear()
        self._thread = threading.Thread(target=self._run, name="cpu-sampler", daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop.set()
        if self._thread:
            self._thread.join(timeout=5.0)

    def _run(self) -> None:
        prev = None
        prev_t = None
        # take an initial snapshot so first interval has a baseline
        found = discover_target_threads(self.extra_names)
        prev = snapshot_thread_times_for(found)
        prev_t = monotonic()
        while not self._stop.wait(self.interval_s):
            now = monotonic()
            found = discover_target_threads(self.extra_names)
            cur = snapshot_thread_times_for(found)
            dt = now - prev_t if prev_t else 0.0
            if dt > 0 and prev is not None:
                sample = self._compute_sample(prev, cur, dt, now)
                with self._lock:
                    self.samples.append(sample)
            prev = cur
            prev_t = now

    def _compute_sample(self, prev: Dict[str, Dict[str, object]], cur: Dict[str, Dict[str, object]],
                        dt: float, ts: float) -> Dict[str, object]:
        entries = []
        for tid, c in cur.items():
            p = prev.get(tid)
            if not p:
                continue
            dticks = (c["total_ticks"] - p["total_ticks"])
            if dticks < 0:
                dticks = 0
            cpu_pct_one_core = (dticks / self.hz) / dt * 100.0 if dt > 0 else 0.0
            entries.append({
                "pid": c["pid"],
                "tid": c["tid"],
                "pid_comm": c.get("pid_comm"),
                "comm": c.get("comm"),
                "cpu_pct_one_core": round(cpu_pct_one_core, 3),
                "delta_ticks": int(dticks),
            })
        entries.sort(key=lambda x: x["cpu_pct_one_core"], reverse=True)
        return {
            "ts_monotonic": ts,
            "interval_s": round(dt, 6),
            "threads": entries,
            "total_tracked_threads": len(entries),
        }

    def summary(self) -> Dict[str, object]:
        with self._lock:
            samples = list(self.samples)
        # Aggregate max/avg per (pid,tid,comm)
        agg: Dict[str, Dict[str, object]] = {}
        for s in samples:
            for e in s.get("threads", []):
                key = f"{e['pid']}:{e['tid']}:{e.get('comm')}"
                a = agg.setdefault(key, {
                    "pid": e["pid"], "tid": e["tid"], "pid_comm": e.get("pid_comm"),
                    "comm": e.get("comm"), "max_cpu_pct_one_core": 0.0,
                    "sum_cpu_pct_one_core": 0.0, "count": 0,
                })
                a["max_cpu_pct_one_core"] = max(a["max_cpu_pct_one_core"], e["cpu_pct_one_core"])
                a["sum_cpu_pct_one_core"] += e["cpu_pct_one_core"]
                a["count"] += 1
        agg_list = []
        for a in agg.values():
            count = a["count"] or 1
            agg_list.append({
                "pid": a["pid"],
                "tid": a["tid"],
                "pid_comm": a.get("pid_comm"),
                "comm": a.get("comm"),
                "max_cpu_pct_one_core": round(a["max_cpu_pct_one_core"], 3),
                "avg_cpu_pct_one_core": round(a["sum_cpu_pct_one_core"] / count, 3),
                "samples": a["count"],
            })
        agg_list.sort(key=lambda x: (x["max_cpu_pct_one_core"], x["avg_cpu_pct_one_core"]), reverse=True)
        return {
            "interval_s": self.interval_s,
            "sample_count": len(samples),
            "top_threads": agg_list[:20],
            "samples": [dict(top=s["threads"][:15], **{k:v for k,v in s.items() if k != "threads"}) for s in samples],
        }


# ---------- trace slicing ----------

def snapshot_trace_offset(trace_path: str) -> int:
    try:
        return os.path.getsize(trace_path)
    except FileNotFoundError:
        return 0


def slice_trace_bytes(trace_path: str, start_offset: int, end_offset: Optional[int] = None) -> bytes:
    with open(trace_path, "rb") as fh:
        fh.seek(start_offset)
        if end_offset is None:
            return fh.read()
        return fh.read(max(0, end_offset - start_offset))


# ---------- run / process control ----------

def terminate_process(proc: subprocess.Popen, grace_s: float = 5.0) -> Dict[str, object]:
    """Terminate then kill if needed. Returns exit info."""
    info: Dict[str, object] = {"pid": proc.pid}
    if proc.poll() is not None:
        info["returncode"] = proc.returncode
        info["signal"] = -proc.returncode if proc.returncode < 0 else None
        info["timed_out"] = False
        return info
    eprint(f"run: terminating pid {proc.pid}")
    try:
        proc.terminate()
    except ProcessLookupError:
        pass
    try:
        proc.wait(timeout=grace_s)
    except subprocess.TimeoutExpired:
        eprint(f"run: killing pid {proc.pid}")
        try:
            proc.kill()
        except ProcessLookupError:
            pass
        try:
            proc.wait(timeout=5.0)
        except subprocess.TimeoutExpired:
            pass
    info["returncode"] = proc.returncode
    info["signal"] = -proc.returncode if proc.returncode is not None and proc.returncode < 0 else None
    info["timed_out"] = False
    return info


def launch_alr(alr_bin: str, out_registry: str, package: str, seconds: int,
               window: bool, extra_env: Dict[str, str], run_log_path: str) -> Tuple[subprocess.Popen, Dict[str, object]]:
    validate_package(package)
    validate_env_overrides(extra_env)
    # Verify the package tree is still contained in the registry before launch.
    package_latest_log_path(out_registry, package)
    env = os.environ.copy()
    env.update({
        "ALR_ROOT": out_registry,
        "ALR_HOST_VULKAN": "1",
        "ALR_MEMORY_MIB": "3072",
        "ALR_FRAME_SIZE": "1920x1080",
        "ALR_FRAME_TRACE": "1",
        "ALR_DISPLAY_REFRESH": "240",
        "ALR_VK_PROFILE": "1",
    })
    if window:
        env["ALR_PRESENT_STATS"] = "1"
        env.setdefault("ALR_MANGOHUD", "0")  # the overlay changes the presentation path being timed
    else:
        # ensure not inherited as enabled accidentally
        env.pop("ALR_PRESENT_STATS", None)
    # Apply --set overrides last.
    env.update(extra_env)
    env.pop("ALR_PRESENT_TRACE", None)
    if window:
        env["ALR_PRESENT_TRACE"] = os.path.join(os.path.dirname(run_log_path), "present.trace")

    cmd = [alr_bin, "run", package, "--engine", "framework",
           "--activity", "android.app.NativeActivity"]
    cmd.append("--window" if window else "--no-window")
    cmd.extend(["--seconds", str(seconds)])

    log_fh = open(run_log_path, "ab", buffering=0)
    eprint(f"run: launching {' '.join(cmd)}")
    eprint(f"run: ALR_ROOT={env.get('ALR_ROOT')}")
    proc = subprocess.Popen(
        cmd,
        stdout=log_fh,
        stderr=subprocess.STDOUT,
        env=env,
        start_new_session=True,
    )
    # We keep log_fh open; it will be closed by caller after proc exits.
    meta = {
        "cmd": cmd,
        "pid": proc.pid,
        "start_monotonic": monotonic(),
        "start_wall": time.strftime("%Y-%m-%dT%H:%M:%S%z", time.localtime()),
        "env": {k: env[k] for k in sorted(env.keys()) if k in RECORD_ENV},
        "log_path": run_log_path,
    }
    return proc, meta, log_fh


# ---------- main orchestration ----------

def parse_set_args(items: Sequence[str]) -> Dict[str, str]:
    out: Dict[str, str] = {}
    for item in items:
        if "=" not in item:
            raise SystemExit(f"error: --set expects KEY=VALUE, got: {item!r}")
        k, v = item.split("=", 1)
        if not k:
            raise SystemExit(f"error: --set key is empty: {item!r}")
        out[k] = v
    return out


def build_arg_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="Deterministic ALR benchmark driver (stdlib only).")
    p.add_argument("--template", required=False, help="Template registry directory to copy")
    p.add_argument("--alr", required=False, help="Path to ALR binary")
    p.add_argument("--out", required=False, help="Output directory (must not exist)")
    p.add_argument("--seconds", type=int, default=84, help="Seconds passed to ALR --seconds (default: 84)")
    p.add_argument("--fullscreen", action="store_true", help="Request fullscreen for the ALR window")
    p.add_argument("--warmup", type=float, default=12.0, help="Warmup seconds before still phase (default: 12)")
    p.add_argument("--label", default="", help="Optional label for this run")
    p.add_argument("--set", action="append", default=[], metavar="KEY=VALUE",
                   help="Extra env var to set (repeatable)")
    p.add_argument("--package", default=DEFAULT_PACKAGE, help=f"Android package (default: {DEFAULT_PACKAGE})")
    g = p.add_mutually_exclusive_group()
    g.add_argument("--window", action="store_true", help="Run with window (sets ALR_PRESENT_STATS=1)")
    g.add_argument("--no-window", action="store_true", help="Run headless (default)")
    p.add_argument("--test", action="store_true", help="Run built-in unit tests and exit")
    p.add_argument("--input-hold", type=float, default=0.09, help=argparse.SUPPRESS)
    return p


def presentation_phase(timestamps, phase):
    start, end = phase["start_monotonic"], phase["end_monotonic"]
    stamps = [ns for ns in timestamps if start * NS_PER_SECOND <= ns < end * NS_PER_SECOND]
    if not stamps:
        return None
    stats = summarize_timestamps(stamps)
    stats["fps"] = len(stamps) / (end - start)
    return stats


def run_benchmark(args: argparse.Namespace) -> int:
    if not args.template or not args.alr or not args.out:
        raise SystemExit("error: --template, --alr, and --out are required (unless --test)")

    template = os.path.realpath(args.template)
    if os.path.commonpath([template, os.path.realpath(args.out)]) == template:
        raise SystemExit("error: --out must be outside the template registry")
    out = ensure_out_dir(args.out)
    out_registry = os.path.join(out, "registry")
    run_log_path = os.path.join(out, "run.log")
    metrics_path = os.path.join(out, "metrics.json")
    still_trace_path = os.path.join(out, "still.trace")
    motion_trace_path = os.path.join(out, "motion.trace")
    latest_log_dst = os.path.join(out, "latest.log")

    extra_env = parse_set_args(args.set)
    validate_env_overrides(extra_env)
    window = bool(args.window)
    package = validate_package(args.package)

    eprint(f"bench: out={out}")
    eprint(f"bench: copying template registry {args.template} -> {out_registry}")
    copy_template_registry(args.template, out_registry, package)
    remove_stale_log(out_registry, package)

    proc = None
    log_fh = None
    run_meta: Dict[str, object] = {}
    exit_info: Dict[str, object] = {}
    phase_metrics: Dict[str, object] = {}
    result: Dict[str, object] = {
        "label": args.label,
        "package": package,
        "out": out,
        "template": os.path.abspath(args.template),
        "alr": os.path.abspath(args.alr),
        "window": window,
        "warmup_s": args.warmup,
        "seconds": args.seconds,
        "env_overrides": {k: v for k, v in extra_env.items() if k in RECORD_ENV},
    }

    try:
        proc, run_meta, log_fh = launch_alr(
            alr_bin=args.alr,
            out_registry=out_registry,
            package=package,
            seconds=args.seconds,
            window=window,
            extra_env=extra_env,
            run_log_path=run_log_path,
        )
        result["run"] = run_meta

        eprint("bench: waiting for frame directory in run.log")
        frame_dir = wait_for_frame_dir(run_log_path, timeout_s=120.0)
        eprint(f"bench: frame directory: {frame_dir}")
        result["frame_dir"] = frame_dir
        trace_path = os.path.join(frame_dir, "frame.trace")
        result["trace_path"] = trace_path

        eprint("bench: waiting for frame.trace to have >= 240 records")
        wait_for_trace_records(trace_path, min_records=240, timeout_s=120.0)
        eprint(f"bench: frame.trace has {count_trace_records(trace_path)} records")

        # Input sequence (taps + wait for PlayerLoaded)
        run_input_sequence(frame_dir, package, out_registry)
        if args.fullscreen and window:
            for _ in range(20):
                r = subprocess.run(["hyprctl", "clients"], capture_output=True, text=True)
                if "class: alr" in (r.stdout or ""):
                    break
                time.sleep(0.2)
            subprocess.run(["hyprctl", "dispatch", "focuswindow", "class:alr"], capture_output=True)
            time.sleep(0.3)
            subprocess.run(["hyprctl", "dispatch", "fullscreen", "0"], capture_output=True)
            time.sleep(1.0)
            eprint("bench: fullscreen dispatched")

        # Ensure process still alive
        if proc.poll() is not None:
            raise RuntimeError(f"ALR exited early with code {proc.returncode}")

        # Warmup
        eprint(f"bench: warmup {args.warmup}s")
        time.sleep(max(0.0, float(args.warmup)))

        # Still phase
        eprint("bench: still phase start (12s)")
        still_start_offset = snapshot_trace_offset(trace_path)
        still_start_mono = monotonic()
        still_sampler = CpuSampler(interval_s=0.5)
        still_sampler.start()
        time.sleep(12.0)
        still_sampler.stop()
        still_end_mono = monotonic()
        still_end_offset = snapshot_trace_offset(trace_path)
        still_bytes = slice_trace_bytes(trace_path, still_start_offset, still_end_offset)
        with open(still_trace_path, "wb") as fh:
            fh.write(still_bytes)
        still_stats = summarize_trace_bytes(still_bytes)
        still_stats["phase"] = "still"
        still_stats["start_monotonic"] = still_start_mono
        still_stats["end_monotonic"] = still_end_mono
        still_stats["trace_start_offset"] = still_start_offset
        still_stats["trace_end_offset"] = still_end_offset
        eprint(f"bench: still phase done fps={still_stats.get('fps', 0):.2f} samples={still_stats.get('samples')}")

        # Motion phase
        eprint("bench: motion phase start (12s)")
        motion_start_offset = snapshot_trace_offset(trace_path)
        motion_start_mono = monotonic()
        motion_sampler = CpuSampler(interval_s=0.5)
        motion_sampler.start()
        motion_meta = run_motion_phase(frame_dir, duration_s=12.0)
        motion_sampler.stop()
        motion_end_mono = monotonic()
        motion_end_offset = snapshot_trace_offset(trace_path)
        motion_bytes = slice_trace_bytes(trace_path, motion_start_offset, motion_end_offset)
        with open(motion_trace_path, "wb") as fh:
            fh.write(motion_bytes)
        motion_stats = summarize_trace_bytes(motion_bytes)
        motion_stats["phase"] = "motion"
        motion_stats["start_monotonic"] = motion_start_mono
        motion_stats["end_monotonic"] = motion_end_mono
        motion_stats["trace_start_offset"] = motion_start_offset
        motion_stats["trace_end_offset"] = motion_end_offset
        motion_stats["input"] = motion_meta
        eprint(f"bench: motion phase done fps={motion_stats.get('fps', 0):.2f} samples={motion_stats.get('samples')}")

        if proc.poll() is not None or min(still_stats["samples"], motion_stats["samples"]) < 2:
            raise RuntimeError("ALR exited early or phase traces are empty")
        phase_metrics = {
            "still": {"cpu": still_sampler.summary()},
            "motion": {"cpu": motion_sampler.summary()},
        }
        result["phases"] = {"still": still_stats, "motion": motion_stats}

    finally:
        # Always try to collect logs and terminate process.
        if proc is not None:
            # A complete run must include teardown and final presentation statistics.
            if proc.poll() is None:
                # Allow boot time in addition to the guest timer.
                try:
                    proc.wait(timeout=max(2.0, args.seconds + 30 - (monotonic() - run_meta["start_monotonic"])) if phase_metrics else 2.0)
                except subprocess.TimeoutExpired:
                    exit_info = terminate_process(proc, grace_s=5.0)
                    exit_info["timed_out"] = True
                else:
                    exit_info = {
                        "pid": proc.pid,
                        "returncode": proc.returncode,
                        "signal": -proc.returncode if proc.returncode is not None and proc.returncode < 0 else None,
                        "timed_out": False,
                    }
            else:
                exit_info = {
                    "pid": proc.pid,
                    "returncode": proc.returncode,
                    "signal": -proc.returncode if proc.returncode is not None and proc.returncode < 0 else None,
                    "timed_out": False,
                }
            run_meta["end_monotonic"] = monotonic()
            run_meta["end_wall"] = time.strftime("%Y-%m-%dT%H:%M:%S%z", time.localtime())
            run_meta["exit"] = exit_info
        if log_fh is not None:
            try:
                log_fh.flush()
                log_fh.close()
            except Exception:
                pass

        # Copy latest.log if present
        latest_src = package_latest_log_path(out_registry, package)
        try:
            if os.path.exists(latest_src):
                shutil.copy2(latest_src, latest_log_dst)
                result["latest_log"] = latest_log_dst
            else:
                result["latest_log"] = None
                eprint(f"bench: latest.log not found at {latest_src}")
        except Exception as exc:
            result["latest_log_error"] = str(exc)
            eprint(f"bench: failed to copy latest.log: {exc}")

        if phase_metrics:
            trace = os.path.join(out, "present.trace")
            timestamps = []
            if window and os.path.isfile(trace):
                with open(trace, "rb") as fh:
                    timestamps, _ = parse_timestamps(fh.read())
            for name, phase in result["phases"].items():
                if window:
                    phase["presented"] = presentation_phase(timestamps, phase)
                phase_metrics[name].update(phase)
            phase_metrics["exit"] = proc.returncode
            phase_metrics["env"] = run_meta["env"]

        # Save metrics
        try:
            with open(metrics_path, "w", encoding="utf-8") as fh:
                json.dump(phase_metrics, fh, indent=2, sort_keys=True)
                fh.write("\n")
            result["metrics_path"] = metrics_path
        except Exception as exc:
            result["metrics_error"] = str(exc)
            eprint(f"bench: failed to write metrics: {exc}")

        result["run_log"] = run_log_path

    # Final JSON to stdout
    json.dump(result, sys.stdout, indent=2, sort_keys=True)
    sys.stdout.write("\n")
    sys.stdout.flush()
    eprint("bench: done")
    return int(proc.returncode != 0 or exit_info.get("timed_out", False))


# ---------- tests ----------

class BenchdriverTests(unittest.TestCase):
    def pack(self, values):
        return b"".join(struct.pack(">Q", v) for v in values)

    def test_parse_timestamps_trailing(self):
        data = self.pack([10, 20]) + b"\x00\x01\x02"
        ts, trailing = parse_timestamps(data)
        self.assertEqual(ts, [10, 20])
        self.assertEqual(trailing, 3)

    def test_percentile_linear_interp(self):
        # same behavior as alr-frame-trace.py
        self.assertIsNone(percentile([], 50))
        self.assertEqual(percentile([1.0], 99), 1.0)
        # 0..100 over 5 values => indices 0..4
        vals = [0.0, 10.0, 20.0, 30.0, 40.0]
        self.assertAlmostEqual(percentile(vals, 0), 0.0)
        self.assertAlmostEqual(percentile(vals, 50), 20.0)
        self.assertAlmostEqual(percentile(vals, 95), 38.0)
        self.assertAlmostEqual(percentile(vals, 100), 40.0)

    def test_summarize_regular(self):
        step = 10_000_000  # 10 ms -> 100 fps
        data = self.pack([1000 + i * step for i in range(101)])
        r = summarize_trace_bytes(data)
        self.assertEqual(r["samples"], 101)
        self.assertAlmostEqual(r["fps"], 100.0, places=6)
        self.assertAlmostEqual(r["frame_ms_p50"], 10.0, places=6)
        self.assertAlmostEqual(r["frame_ms_p95"], 10.0, places=6)
        self.assertAlmostEqual(r["frame_ms_p99"], 10.0, places=6)
        self.assertEqual(r["trailing_incomplete_bytes"], 0)

    def test_summarize_variable(self):
        # deltas: 10ms (100fps), 20ms (50fps), 5ms (200fps)
        stamps = [0, 10_000_000, 30_000_000, 35_000_000]
        r = summarize_timestamps(stamps)
        self.assertEqual(r["samples"], 4)
        self.assertAlmostEqual(r["frame_ms_p50"], 10.0, places=6)
        self.assertAlmostEqual(r["frame_ms_p95"], 19.0, places=6)
        self.assertAlmostEqual(r["frame_ms_p99"], 19.8, places=6)
        self.assertAlmostEqual(r["fps"], 3 * NS_PER_SECOND / 35_000_000, places=6)

    def test_summarize_empty(self):
        r = summarize_trace_bytes(b"")
        self.assertEqual(r["samples"], 0)
        self.assertEqual(r["fps"], 0.0)
        self.assertIsNone(r["frame_ms_p50"])

    def test_parse_set_args(self):
        self.assertEqual(parse_set_args(["A=1", "B=two=2"]), {"A": "1", "B": "two=2"})

    def test_parse_set_args_rejects_bad(self):
        with self.assertRaises(SystemExit):
            parse_set_args(["NOEQ"])

    def test_slice_trace_bytes(self):
        data = self.pack([1, 2, 3, 4, 5])
        path = os.path.join(self._tmp(), "t.trace")
        with open(path, "wb") as fh:
            fh.write(data)
        self.assertEqual(slice_trace_bytes(path, 0, 16), self.pack([1, 2]))
        self.assertEqual(slice_trace_bytes(path, 16), self.pack([3, 4, 5]))
        self.assertEqual(snapshot_trace_offset(path), 40)

    def test_input_event_pack(self):
        b = INPUT_EVENT.pack(2, 0, 1300, 515)
        self.assertEqual(len(b), 6)
        self.assertEqual(struct.unpack(">BBHH", b), (2, 0, 1300, 515))

    def test_validate_package_accepts_normal(self):
        self.assertEqual(validate_package("com.example.app"), "com.example.app")

    def test_validate_package_rejects_traversal(self):
        for bad in ("", ".", "..", "../x", "com/example", "/tmp/x",
                    "com..app", ".com", "com.", "com\\app", "a\x00b"):
            with self.assertRaises(SystemExit, msg=repr(bad)):
                validate_package(bad)

    def test_package_path_stays_inside_registry(self):
        tmp = self._tmp()
        registry = os.path.join(tmp, "registry")
        os.makedirs(registry)
        path = package_latest_log_path(registry, "com.example.app")
        self.assertEqual(
            os.path.realpath(path),
            os.path.realpath(os.path.join(
                registry, "apps/com.example.app/data/external/Android/data/"
                "com.example.app/files/logs/latest.log")),
        )

    def test_cpu_average_includes_idle_intervals(self):
        sampler = CpuSampler()
        thread = {"pid": "1", "tid": "1", "comm": "worker", "total_ticks": 0}
        start = {"1": thread}
        end = {"1": dict(thread, total_ticks=sampler.hz)}
        sampler.samples = [sampler._compute_sample(start, end, 1, 1),
                           sampler._compute_sample(end, end, 1, 2)]
        self.assertEqual(sampler.summary()["top_threads"][0]["avg_cpu_pct_one_core"], 50)

    def test_registry_rejects_nested_output_and_cache_link(self):
        root = self._tmp()
        template = os.path.join(root, "template")
        os.makedirs(template)
        with self.assertRaises(SystemExit):
            copy_template_registry(template, os.path.join(template, "copy"))
        os.symlink(root, os.path.join(template, "cache"))
        with self.assertRaises(SystemExit):
            copy_template_registry(template, os.path.join(root, "copy"))

    def test_presentation_phase(self):
        phase = {"start_monotonic": 1.0, "end_monotonic": 2.0}
        stats = presentation_phase([1, 10**9, 1500000000, 2*10**9], phase)
        self.assertEqual(stats["fps"], 2)
        self.assertIsNone(presentation_phase([], phase))

    def test_contains_rejects_escaping_symlink(self):
        tmp = self._tmp()
        registry = os.path.join(tmp, "registry")
        outside = os.path.join(tmp, "outside")
        os.makedirs(registry)
        os.makedirs(outside)
        os.symlink(outside, os.path.join(registry, "apps"))
        with self.assertRaises(SystemExit):
            package_latest_log_path(registry, "com.example.app")

    def test_template_rejects_linked_writable_path(self):
        tmp = self._tmp()
        template = os.path.join(tmp, "template")
        outside = os.path.join(tmp, "outside")
        os.makedirs(os.path.join(template, "apps", "com.example.app"))
        os.makedirs(outside)
        sentinel = os.path.join(outside, "latest.log")
        with open(sentinel, "w", encoding="utf-8") as fh:
            fh.write("external sentinel\n")
        os.symlink(outside, os.path.join(template, "apps", "com.example.app", "data"))
        with self.assertRaises(SystemExit):
            copy_template_registry(template, os.path.join(tmp, "copy"), "com.example.app")
        with open(sentinel, "r", encoding="utf-8") as fh:
            self.assertEqual(fh.read(), "external sentinel\n")

    def test_template_copy_isolates_saves_and_cleanup(self):
        tmp = self._tmp()
        template = os.path.join(tmp, "template")
        rel = os.path.join(
            "apps", "com.example.app", "data", "external", "Android", "data",
            "com.example.app", "files", "logs")
        os.makedirs(os.path.join(template, rel))
        template_log = os.path.join(template, rel, "latest.log")
        with open(template_log, "w", encoding="utf-8") as fh:
            fh.write("template\n")
        registry = os.path.join(tmp, "registry")
        copy_template_registry(template, registry, "com.example.app")
        copied_log = package_latest_log_path(registry, "com.example.app")
        self.assertFalse(os.path.samefile(template_log, copied_log))
        remove_stale_log(registry, "com.example.app")
        self.assertFalse(os.path.exists(copied_log))
        with open(template_log, "r", encoding="utf-8") as fh:
            self.assertEqual(fh.read(), "template\n")

    def test_cleanup_rejects_linked_writable_path(self):
        tmp = self._tmp()
        registry = os.path.join(tmp, "registry")
        outside = os.path.join(tmp, "outside")
        os.makedirs(os.path.join(registry, "apps", "com.example.app"))
        os.makedirs(outside)
        sentinel = os.path.join(outside, "latest.log")
        with open(sentinel, "w", encoding="utf-8") as fh:
            fh.write("external sentinel\n")
        os.symlink(outside, os.path.join(registry, "apps", "com.example.app", "data"))
        with self.assertRaises(SystemExit):
            remove_stale_log(registry, "com.example.app")
        with open(sentinel, "r", encoding="utf-8") as fh:
            self.assertEqual(fh.read(), "external sentinel\n")

    def test_alr_root_override_rejected(self):
        validate_env_overrides({"ALR_CPU": "cortex-a72"})
        with self.assertRaises(SystemExit):
            validate_env_overrides({"ALR_ROOT": "/tmp/other"})

    def _tmp(self):
        import tempfile
        d = tempfile.mkdtemp(prefix="benchdriver-test-")
        self.addCleanup(shutil.rmtree, d, True)
        return d


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(argv)
    if args.test:
        suite = unittest.main(module=__name__, argv=[sys.argv[0]], exit=False, verbosity=2)
        return 0 if suite.result.wasSuccessful() else 1
    return run_benchmark(args)


if __name__ == "__main__":
    raise SystemExit(main())
