#!/usr/bin/env python3
"""Profile per-thread CPU, runnable queue delay and context switches on Linux.

Stdlib only.  Reads /proc/<pid>/task/<tid>/{stat,status,schedstat} for the
explicitly listed PIDs and reports per-thread deltas as JSON.

Wall time is split into three disjoint buckets:
  * cpu_seconds       - scheduled on a CPU (running)
  * run_delay_seconds - runnable but queued for a CPU (saturation / queueing)
  * waiting_seconds   - neither running nor runnable (sleeping, blocked on
                        I/O, locks or IPC)

"saturated" means the thread was runnable (running + queued) for most of its
observed lifetime.  A saturated thread may still show low cpu_ratio when
runnable queue delay is high; mostly_waiting means it was blocked/sleeping.

Sources and fallbacks:
  * runtime and runnable delay come from schedstat (nanosecond resolution)
    when present; otherwise CPU time falls back to stat utime+stime ticks and
    run_delay is reported as null.
  * context switches and IO delay come from status / stat delayacct ticks.
  * Thread identity is (pid, tid, starttime), so PID/TID reuse never merges
    a new thread with an old one.  Vanished threads keep their totals and are
    marked ended_early; unreadable tasks are skipped.

Run with --test for the built-in synthetic /proc snapshot tests.
"""

import argparse
import json
import math
import os
import sys
import time
import unittest
from typing import Any, Dict, List, Optional, Sequence, Set, Tuple

NS_PER_SECOND = 1_000_000_000
PROC_ROOT = "/proc"

# Interpretation thresholds (ratios are over observed thread lifetime).
CPU_BOUND_RATIO = 0.80           # running >= 80%
SATURATED_DEMAND_RATIO = 0.80    # running + runnable queue >= 80%
RUN_DELAY_WARN_RATIO = 0.05      # queued for a CPU >= 5%
MOSTLY_WAITING_RATIO = 0.50      # sleeping/blocked >= 50%
IO_BLOCKED_RATIO = 0.10          # delayacct IO-blocked >= 10%
MANY_VOLUNTARY_RATE = 100.0      # voluntary switches per second


def clock_ticks_per_second() -> int:
    try:
        value = os.sysconf("SC_CLK_TCK")
        if isinstance(value, int) and value > 0:
            return value
    except (AttributeError, OSError, ValueError):
        pass
    return 100


def parse_task_stat(text: str) -> Optional[Dict[str, Any]]:
    """Parse /proc/<pid>[/task/<tid>]/stat, tolerating comm with spaces/parens."""
    if not text:
        return None
    left = text.find("(")
    right = text.rfind(")")
    if left < 0 or right <= left:
        return None
    try:
        pid = int(text[:left].strip())
    except ValueError:
        return None
    name = text[left + 1:right]
    rest = text[right + 1:].split()
    if len(rest) < 20:
        return None
    try:
        state = rest[0]
        if len(state) != 1:
            return None
        utime_ticks = int(rest[11])    # field 14
        stime_ticks = int(rest[12])    # field 15
        starttime_ticks = int(rest[19])  # field 22
        delayacct_ticks = int(rest[39]) if len(rest) > 39 else 0  # field 42
    except (ValueError, IndexError):
        return None
    return {
        "pid": pid,
        "name": name,
        "state": state,
        "utime_ticks": utime_ticks,
        "stime_ticks": stime_ticks,
        "starttime_ticks": starttime_ticks,
        "delayacct_ticks": delayacct_ticks,
    }


def parse_status_switches(text: Optional[str]) -> Dict[str, Optional[int]]:
    result: Dict[str, Optional[int]] = {
        "voluntary_ctxt_switches": None,
        "nonvoluntary_ctxt_switches": None,
    }
    if not text:
        return result
    for line in text.splitlines():
        key, sep, value = line.partition(":")
        if not sep:
            continue
        key = key.strip()
        if key in result:
            try:
                result[key] = int(value.strip())
            except ValueError:
                pass
    return result


def parse_schedstat(text: Optional[str]) -> Optional[Dict[str, int]]:
    """Parse schedstat: runtime_ns run_delay_ns timeslices."""
    if not text:
        return None
    parts = text.split()
    if len(parts) < 3:
        return None
    try:
        return {
            "runtime_ns": int(parts[0]),
            "run_delay_ns": int(parts[1]),
            "timeslices": int(parts[2]),
        }
    except ValueError:
        return None


def _read_text(path: str) -> Optional[str]:
    try:
        with open(path, "r", errors="replace") as handle:
            return handle.read()
    except OSError:
        return None


def read_task_snapshot(
    proc_root: str, pid: int, tid: int, ns_per_tick: float
) -> Optional[Dict[str, Any]]:
    base = os.path.join(proc_root, str(pid), "task", str(tid))
    stat_text = _read_text(os.path.join(base, "stat"))
    st = parse_task_stat(stat_text) if stat_text is not None else None
    if st is None:
        return None
    status = parse_status_switches(_read_text(os.path.join(base, "status")))
    sched = parse_schedstat(_read_text(os.path.join(base, "schedstat")))
    cpu_ticks = st["utime_ticks"] + st["stime_ticks"]
    if sched is not None:
        cpu_ns = sched["runtime_ns"]
        run_delay_ns: Optional[int] = sched["run_delay_ns"]
        timeslices: Optional[int] = sched["timeslices"]
        cpu_source = "schedstat"
    else:
        cpu_ns = int(round(cpu_ticks * ns_per_tick))
        run_delay_ns = None
        timeslices = None
        cpu_source = "stat_ticks"
    has_switches = (
        status["voluntary_ctxt_switches"] is not None
        and status["nonvoluntary_ctxt_switches"] is not None
    )
    return {
        "pid": pid,
        "tid": tid,
        "name": st["name"],
        "state": st["state"],
        "starttime_ticks": st["starttime_ticks"],
        "counters": {
            "cpu_ns": cpu_ns,
            "cpu_ticks": cpu_ticks,
            "run_delay_ns": run_delay_ns,
            "timeslices": timeslices,
            "blocked_ticks": st["delayacct_ticks"],
            "voluntary": status["voluntary_ctxt_switches"],
            "involuntary": status["nonvoluntary_ctxt_switches"],
        },
        "cpu_source": cpu_source,
        "has_schedstat": sched is not None,
        "has_switches": has_switches,
    }


def snapshot_tasks(
    proc_root: str, pids: Sequence[int], ns_per_tick: float
) -> Tuple[Dict[Tuple[int, int, int], Dict[str, Any]], Dict[int, int]]:
    """Read all currently visible tasks for the given PIDs.

    Returns (records keyed by (pid, tid, starttime), process starttimes).
    Tolerates PIDs and threads disappearing between listdir and read.
    """
    records: Dict[Tuple[int, int, int], Dict[str, Any]] = {}
    proc_starts: Dict[int, int] = {}
    for pid in pids:
        task_dir = os.path.join(proc_root, str(pid), "task")
        try:
            names = os.listdir(task_dir)
        except OSError:
            names = []
        pid_stat_text = _read_text(os.path.join(proc_root, str(pid), "stat"))
        pid_st = parse_task_stat(pid_stat_text) if pid_stat_text is not None else None
        if pid_st is not None:
            proc_starts[pid] = pid_st["starttime_ticks"]
        for entry_name in names:
            if not entry_name.isdigit():
                continue
            tid = int(entry_name)
            rec = read_task_snapshot(proc_root, pid, tid, ns_per_tick)
            if rec is None:
                continue  # thread exited between listdir and read
            if pid not in proc_starts and tid == pid:
                proc_starts[pid] = rec["starttime_ticks"]
            key = (pid, tid, rec["starttime_ticks"])
            records[key] = rec
    return records, proc_starts


def _round(value: Optional[float], digits: int = 9) -> Optional[float]:
    if value is None:
        return None
    return round(value, digits)


class ProfileAccumulator:
    """Accumulate per-thread counter deltas from successive /proc snapshots."""

    def __init__(self, ns_per_tick: float) -> None:
        self.ns_per_tick = ns_per_tick
        self.entries: Dict[Tuple[int, int, int], Dict[str, Any]] = {}
        self.observed_pids: Set[int] = set()
        self.pid_starttimes: Dict[int, Set[int]] = {}
        self.samples = 0
        self.first_ts: Optional[int] = None
        self.last_ts: Optional[int] = None

    def _new_entry(self, ts_ns: int, rec: Dict[str, Any]) -> Dict[str, Any]:
        counters = rec["counters"]
        return {
            "pid": rec["pid"],
            "tid": rec["tid"],
            "starttime_ticks": rec["starttime_ticks"],
            "name": rec["name"],
            "first_ts": ts_ns,
            "last_ts": ts_ns,
            "prev": dict(counters),
            "samples": 1,
            "state_counts": {rec["state"]: 1},
            "last_state": rec["state"],
            "cpu_ns": 0,
            "run_delay_ns": 0,
            "blocked_ticks": 0,
            "timeslices": 0,
            "voluntary": 0,
            "involuntary": 0,
            "schedstat_ok": rec["has_schedstat"],
            "timeslices_ok": rec["has_schedstat"] and counters["timeslices"] is not None,
            "switches_ok": rec["has_switches"],
            "cpu_source": rec["cpu_source"],
            "counter_resets": 0,
            "ended": False,
        }

    def _update_entry(self, entry: Dict[str, Any], ts_ns: int, rec: Dict[str, Any]) -> None:
        entry["samples"] += 1
        state = rec["state"]
        entry["state_counts"][state] = entry["state_counts"].get(state, 0) + 1
        entry["last_state"] = state
        entry["name"] = rec["name"]
        counters = rec["counters"]
        previous = entry["prev"]

        def delta(name: str) -> Optional[int]:
            new_value = counters.get(name)
            old_value = previous.get(name)
            if new_value is None or old_value is None:
                return None
            if new_value < old_value:
                entry["counter_resets"] += 1
                return 0
            return new_value - old_value

        cpu_delta = delta("cpu_ns")
        if cpu_delta is not None:
            entry["cpu_ns"] += cpu_delta
        if rec["cpu_source"] != entry["cpu_source"]:
            entry["cpu_source"] = "mixed"

        if rec["has_schedstat"] and previous.get("run_delay_ns") is not None:
            run_delay_delta = delta("run_delay_ns")
            if run_delay_delta is not None:
                entry["run_delay_ns"] += run_delay_delta
            slice_delta = delta("timeslices")
            if slice_delta is not None:
                entry["timeslices"] += slice_delta

        blocked_delta = delta("blocked_ticks")
        if blocked_delta is not None:
            entry["blocked_ticks"] += blocked_delta

        entry["schedstat_ok"] = entry["schedstat_ok"] and rec["has_schedstat"]
        entry["switches_ok"] = entry["switches_ok"] and rec["has_switches"]
        if rec["has_switches"] and previous.get("voluntary") is not None:
            vol_delta = delta("voluntary")
            if vol_delta is not None:
                entry["voluntary"] += vol_delta
            invol_delta = delta("involuntary")
            if invol_delta is not None:
                entry["involuntary"] += invol_delta

        entry["prev"] = dict(counters)
        entry["last_ts"] = ts_ns
        entry["ended"] = False

    def observe(
        self,
        ts_ns: int,
        records: Dict[Tuple[int, int, int], Dict[str, Any]],
        proc_starts: Dict[int, int],
    ) -> None:
        self.samples += 1
        if self.first_ts is None:
            self.first_ts = ts_ns
        self.last_ts = ts_ns
        self.observed_pids.update(proc_starts.keys())
        for pid, starttime in proc_starts.items():
            self.pid_starttimes.setdefault(pid, set()).add(starttime)
        current_keys = set(records)
        for key, rec in records.items():
            self.observed_pids.add(rec["pid"])
            entry = self.entries.get(key)
            if entry is None:
                self.entries[key] = self._new_entry(ts_ns, rec)
            else:
                self._update_entry(entry, ts_ns, rec)
        for key, entry in self.entries.items():
            if key not in current_keys and not entry["ended"]:
                entry["ended"] = True

    def build_result(self, requested_pids: Sequence[int], run_start_ns: int) -> Dict[str, Any]:
        threads: List[Dict[str, Any]] = []
        metrics_by_key: Dict[Tuple[int, int, int], Dict[str, Any]] = {}

        for key in sorted(self.entries, key=lambda k: (k[0], k[1], k[2])):
            entry = self.entries[key]
            m = self._metrics(entry)
            metrics_by_key[key] = m
            signals = self._signals(m)
            state_fractions = {
                state: _round(count / entry["samples"])
                for state, count in sorted(entry["state_counts"].items())
            }
            threads.append({
                "pid": entry["pid"],
                "tid": entry["tid"],
                "name": entry["name"],
                "starttime_ticks": entry["starttime_ticks"],
                "observed_seconds": _round(m["observed_seconds"]),
                "samples": entry["samples"],
                "state_counts": dict(sorted(entry["state_counts"].items())),
                "state_fractions": state_fractions,
                "cpu_seconds": _round(m["cpu_ns"] / NS_PER_SECOND),
                "cpu_ratio": _round(m["cpu_ratio"]),
                "cpu_source": entry["cpu_source"],
                "run_delay_seconds": _round(
                    None if m["run_delay_ns"] is None else m["run_delay_ns"] / NS_PER_SECOND
                ),
                "run_delay_ratio": _round(m["run_delay_ratio"]),
                "demand_ratio": _round(m["demand_ratio"]),
                "waiting_seconds": _round(m["waiting_ns"] / NS_PER_SECOND),
                "waiting_ratio": _round(m["waiting_ratio"]),
                "io_blocked_seconds": _round(m["blocked_ns"] / NS_PER_SECOND),
                "io_blocked_ratio": _round(m["blocked_ratio"]),
                "voluntary_switches": m["voluntary"],
                "involuntary_switches": m["involuntary"],
                "switches_per_second": _round(m["switch_rate"], 6),
                "timeslices": m["timeslices"],
                "signals": signals,
                "counter_resets": entry["counter_resets"],
                "ended_early": entry["ended"],
                "first_seen_after_seconds": _round(
                    max(0, entry["first_ts"] - run_start_ns) / NS_PER_SECOND
                ),
                "last_seen_after_seconds": _round(
                    max(0, entry["last_ts"] - run_start_ns) / NS_PER_SECOND
                ),
            })

        processes: Dict[str, Dict[str, Any]] = {}
        for pid in requested_pids:
            pid_entries = [e for k, e in self.entries.items() if k[0] == pid]
            pid_metrics = [metrics_by_key[k] for k in sorted(metrics_by_key) if k[0] == pid]
            starts = sorted(self.pid_starttimes.get(pid, set()))
            if pid_entries:
                first_ts = min(e["first_ts"] for e in pid_entries)
                last_ts = max(e["last_ts"] for e in pid_entries)
                wall_ns = max(0, last_ts - first_ts)
                cpu_ns = sum(m["cpu_ns"] for m in pid_metrics)
                waiting_ns = sum(m["waiting_ns"] for m in pid_metrics)
                blocked_ns = sum(m["blocked_ns"] for m in pid_metrics)
                run_delay_ns = (
                    sum(m["run_delay_ns"] for m in pid_metrics)
                    if all(m["run_delay_ns"] is not None for m in pid_metrics)
                    else None
                )
                if wall_ns > 0:
                    cpu_cores = cpu_ns / wall_ns
                    waiting_cores = waiting_ns / wall_ns
                    run_delay_cores = (
                        run_delay_ns / wall_ns if run_delay_ns is not None else None
                    )
                else:
                    cpu_cores = waiting_cores = run_delay_cores = None
                switches_ok = all(m["voluntary"] is not None for m in pid_metrics)
                vol_total = sum(m["voluntary"] or 0 for m in pid_metrics) if switches_ok else None
                invol_total = (
                    sum(m["involuntary"] or 0 for m in pid_metrics) if switches_ok else None
                )
            else:
                wall_ns = cpu_ns = waiting_ns = blocked_ns = 0
                run_delay_ns = None
                cpu_cores = waiting_cores = run_delay_cores = None
                vol_total = invol_total = None
            all_signals = [self._signals(m) for m in pid_metrics]
            processes[str(pid)] = {
                "pid": pid,
                "present": pid in self.observed_pids,
                "pid_reused": len(starts) > 1,
                "process_starttime_ticks": starts,
                "threads_seen": len(pid_entries),
                "threads_ended_early": sum(1 for e in pid_entries if e["ended"]),
                "observed_seconds": _round(wall_ns / NS_PER_SECOND),
                "cpu_seconds": _round(cpu_ns / NS_PER_SECOND),
                "cpu_cores": _round(cpu_cores),
                "run_delay_seconds": _round(
                    None if run_delay_ns is None else run_delay_ns / NS_PER_SECOND
                ),
                "run_delay_cores": _round(run_delay_cores),
                "waiting_seconds": _round(waiting_ns / NS_PER_SECOND),
                "waiting_cores": _round(waiting_cores),
                "io_blocked_seconds": _round(blocked_ns / NS_PER_SECOND),
                "voluntary_switches": vol_total,
                "involuntary_switches": invol_total,
                "saturated_threads": sum(1 for s in all_signals if "saturated" in s),
                "cpu_bound_threads": sum(1 for s in all_signals if "cpu_bound" in s),
                "queue_waiting_threads": sum(
                    1 for s in all_signals if "runnable_queue_wait" in s
                ),
                "mostly_waiting_threads": sum(
                    1 for s in all_signals if "mostly_waiting" in s
                ),
            }

        return {"threads": threads, "processes": processes}

    def _metrics(self, entry: Dict[str, Any]) -> Dict[str, Any]:
        wall_ns = max(0, entry["last_ts"] - entry["first_ts"])
        observed_seconds = wall_ns / NS_PER_SECOND if wall_ns > 0 else 0.0
        cpu_ns = entry["cpu_ns"]
        run_delay_ns = entry["run_delay_ns"] if entry["schedstat_ok"] else None
        waiting_ns = 0
        if wall_ns > 0:
            cpu_ratio: Optional[float] = cpu_ns / wall_ns
            if run_delay_ns is not None:
                run_delay_ratio: Optional[float] = run_delay_ns / wall_ns
                demand_ratio: Optional[float] = cpu_ratio + run_delay_ratio
                waiting_ns = max(0, wall_ns - cpu_ns - run_delay_ns)
            else:
                run_delay_ratio = None
                demand_ratio = cpu_ratio
                waiting_ns = max(0, wall_ns - cpu_ns)
            waiting_ratio: Optional[float] = waiting_ns / wall_ns
        else:
            cpu_ratio = run_delay_ratio = demand_ratio = waiting_ratio = None
        blocked_ns = int(round(entry["blocked_ticks"] * self.ns_per_tick))
        blocked_ratio = blocked_ns / wall_ns if wall_ns > 0 else None
        if entry["switches_ok"]:
            voluntary: Optional[int] = entry["voluntary"]
            involuntary: Optional[int] = entry["involuntary"]
            switch_rate = (
                (voluntary + involuntary) / observed_seconds
                if observed_seconds > 0 else None
            )
            voluntary_rate = (
                voluntary / observed_seconds if observed_seconds > 0 else None
            )
        else:
            voluntary = involuntary = switch_rate = voluntary_rate = None
        return {
            "observed_seconds": observed_seconds,
            "cpu_ns": cpu_ns,
            "cpu_ratio": cpu_ratio,
            "run_delay_ns": run_delay_ns,
            "run_delay_ratio": run_delay_ratio,
            "demand_ratio": demand_ratio,
            "waiting_ns": waiting_ns,
            "waiting_ratio": waiting_ratio,
            "blocked_ns": blocked_ns,
            "blocked_ratio": blocked_ratio,
            "voluntary": voluntary,
            "involuntary": involuntary,
            "switch_rate": switch_rate,
            "voluntary_rate": voluntary_rate,
            "timeslices": entry["timeslices"] if entry["timeslices_ok"] else None,
        }

    @staticmethod
    def _signals(m: Dict[str, Any]) -> List[str]:
        signals: List[str] = []
        if m["cpu_ratio"] is not None and m["cpu_ratio"] >= CPU_BOUND_RATIO:
            signals.append("cpu_bound")
        if m["demand_ratio"] is not None and m["demand_ratio"] >= SATURATED_DEMAND_RATIO:
            signals.append("saturated")
        if (
            m["run_delay_ratio"] is not None
            and m["run_delay_ratio"] >= RUN_DELAY_WARN_RATIO
        ):
            signals.append("runnable_queue_wait")
        if m["waiting_ratio"] is not None and m["waiting_ratio"] >= MOSTLY_WAITING_RATIO:
            signals.append("mostly_waiting")
        if m["blocked_ratio"] is not None and m["blocked_ratio"] >= IO_BLOCKED_RATIO:
            signals.append("io_blocked")
        if (
            m["voluntary_rate"] is not None
            and m["voluntary_rate"] >= MANY_VOLUNTARY_RATE
            and m["waiting_ratio"] is not None
            and m["waiting_ratio"] >= MOSTLY_WAITING_RATIO
        ):
            signals.append("many_voluntary_switches")
        return signals


def profile_pids(
    pids: Sequence[int],
    *,
    interval: float = 0.1,
    duration: Optional[float] = None,
    samples: Optional[int] = None,
    proc_root: str = PROC_ROOT,
    ns_per_tick: Optional[float] = None,
    monotonic_ns=None,
    sleep=None,
    on_sample=None,
) -> Dict[str, Any]:
    """Sample per-thread counters for the given PIDs and return a JSON-ready dict.

    duration and samples are mutually exclusive.  If both are None, duration
    defaults to 5 seconds.  duration=0 or samples=1 yields one snapshot and no
    deltas.  monotonic_ns, sleep and on_sample are injectable for tests.
    """
    requested_pids: List[int] = []
    for pid in pids:
        if pid not in requested_pids:
            requested_pids.append(int(pid))
    if samples is not None and duration is not None:
        raise ValueError("use either duration or samples, not both")
    if samples is None and duration is None:
        duration = 5.0
    if samples is not None and samples < 1:
        raise ValueError("samples must be at least 1")
    if duration is not None and (not math.isfinite(duration) or duration < 0):
        raise ValueError("duration must be finite and non-negative")
    if not math.isfinite(interval) or interval <= 0:
        raise ValueError("interval must be finite and positive")
    if ns_per_tick is None:
        ns_per_tick = NS_PER_SECOND / clock_ticks_per_second()
    if monotonic_ns is None:
        monotonic_ns = time.monotonic_ns
    if sleep is None:
        sleep = time.sleep

    interval_ns = int(round(interval * NS_PER_SECOND))
    run_start_ns = int(monotonic_ns())
    duration_ns = int(round(duration * NS_PER_SECOND)) if duration is not None else None
    accumulator = ProfileAccumulator(ns_per_tick)
    sample_index = 0

    while True:
        ts_ns = int(monotonic_ns())
        records, proc_starts = snapshot_tasks(proc_root, requested_pids, ns_per_tick)
        accumulator.observe(ts_ns, records, proc_starts)
        sample_index += 1
        if on_sample is not None:
            on_sample(sample_index, records)
        if samples is not None:
            if sample_index >= samples:
                break
        elif ts_ns - run_start_ns >= duration_ns:
            break
        target_ns = run_start_ns + sample_index * interval_ns
        if duration_ns is not None and target_ns > run_start_ns + duration_ns:
            target_ns = run_start_ns + duration_ns
        wait_ns = target_ns - int(monotonic_ns())
        if wait_ns > 0:
            sleep(wait_ns / NS_PER_SECOND)

    built = accumulator.build_result(requested_pids, run_start_ns)
    wall_ns = 0
    if accumulator.first_ts is not None and accumulator.last_ts is not None:
        wall_ns = max(0, accumulator.last_ts - accumulator.first_ts)
    present = set(accumulator.observed_pids)
    return {
        "schema": "alr-profile-threads/1",
        "clock_ticks_per_second": clock_ticks_per_second(),
        "ns_per_tick": ns_per_tick,
        "proc_root": proc_root,
        "pids_requested": requested_pids,
        "pids_missing": [p for p in requested_pids if p not in present],
        "interval_seconds": interval,
        "samples": accumulator.samples,
        "wall_seconds": _round(wall_ns / NS_PER_SECOND),
        "threads": built["threads"],
        "processes": built["processes"],
    }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Per-thread CPU, runnable queue delay and context switch profiler."
    )
    parser.add_argument("pids", nargs="*", type=int, help="explicit PIDs to profile")
    parser.add_argument("--interval", type=float, default=0.1, help="sample period (s)")
    parser.add_argument("--duration", type=float, default=None, help="run length (s)")
    parser.add_argument("--samples", type=int, default=None, help="number of snapshots")
    parser.add_argument("--proc-root", default=PROC_ROOT, help="procfs mount point")
    parser.add_argument("--indent", type=int, default=None)
    parser.add_argument("--test", action="store_true", help="run built-in tests")
    return parser


def main(argv: Optional[Sequence[str]] = None) -> int:
    args = build_parser().parse_args(argv)
    if args.test:
        suite = unittest.main(module=__name__, argv=[sys.argv[0]], exit=False)
        return int(not suite.result.wasSuccessful())

    if not args.pids:
        print("error: at least one PID is required", file=sys.stderr)
        return 2
    if not math.isfinite(args.interval) or args.interval <= 0:
        print("error: --interval must be finite and positive", file=sys.stderr)
        return 2
    if args.duration is not None and (
        not math.isfinite(args.duration) or args.duration < 0
    ):
        print("error: --duration must be finite and non-negative", file=sys.stderr)
        return 2
    if args.samples is not None and args.samples < 1:
        print("error: --samples must be at least 1", file=sys.stderr)
        return 2
    if args.duration is not None and args.samples is not None:
        print("error: use either --duration or --samples, not both", file=sys.stderr)
        return 2

    try:
        result = profile_pids(
            args.pids,
            interval=args.interval,
            duration=args.duration,
            samples=args.samples,
            proc_root=args.proc_root,
        )
    except Exception as exc:  # pragma: no cover - defensive
        print("error: %s" % exc, file=sys.stderr)
        return 1
    json.dump(result, sys.stdout, indent=args.indent, sort_keys=True)
    sys.stdout.write("\n")
    return 0


# --------------------------------------------------------------------------
# Synthetic /proc snapshot tests
# --------------------------------------------------------------------------

def _build_stat_text(
    tid: int,
    name: str,
    state: str = "R",
    utime: int = 0,
    stime: int = 0,
    starttime: int = 100,
    delayacct: int = 0,
    field_count: int = 52,
) -> str:
    fields = ["0"] * field_count
    fields[0] = str(tid)
    fields[1] = "(" + name + ")"
    fields[2] = state
    fields[13] = str(utime)       # field 14 utime
    fields[14] = str(stime)       # field 15 stime
    fields[21] = str(starttime)   # field 22 starttime
    fields[41] = str(delayacct)   # field 42 delayacct_blkio_ticks
    return " ".join(fields) + "\n"


def write_task(
    root: str,
    pid: int,
    tid: int,
    *,
    name: str = "worker",
    state: str = "R",
    utime: int = 0,
    stime: int = 0,
    starttime: int = 100,
    delayacct: int = 0,
    runtime_ns: Optional[int] = None,
    run_delay_ns: int = 0,
    timeslices: int = 0,
    vol: int = 0,
    invol: int = 0,
    write_status: bool = True,
    write_schedstat: bool = True,
) -> None:
    task_dir = os.path.join(root, str(pid), "task", str(tid))
    os.makedirs(task_dir, exist_ok=True)
    with open(os.path.join(task_dir, "stat"), "w") as handle:
        handle.write(_build_stat_text(
            tid, name, state, utime, stime, starttime, delayacct
        ))
    if write_status:
        with open(os.path.join(task_dir, "status"), "w") as handle:
            handle.write(
                "Name:\t%s\nState:\t%s\nTgid:\t%d\nPid:\t%d\n"
                "voluntary_ctxt_switches:\t%d\n"
                "nonvoluntary_ctxt_switches:\t%d\n"
                % (name, state, pid, tid, vol, invol)
            )
    if write_schedstat:
        if runtime_ns is None:
            runtime_ns = 0
        with open(os.path.join(task_dir, "schedstat"), "w") as handle:
            handle.write("%d %d %d\n" % (runtime_ns, run_delay_ns, timeslices))


def remove_task(root: str, pid: int, tid: int) -> None:
    import shutil
    shutil.rmtree(os.path.join(root, str(pid), "task", str(tid)), ignore_errors=True)


class FakeClock:
    def __init__(self, start_ns: int = 0) -> None:
        self.now_ns = start_ns
        self.sleeps: List[float] = []

    def monotonic_ns(self) -> int:
        return self.now_ns

    def sleep(self, seconds: float) -> None:
        self.sleeps.append(seconds)
        self.now_ns += int(round(seconds * NS_PER_SECOND))


class ProfileThreadsTests(unittest.TestCase):
    def setUp(self) -> None:
        import tempfile
        self._tmp = tempfile.TemporaryDirectory()
        self.root = self._tmp.name
        self.tick_ns = 10_000_000  # 100 Hz ticks

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def run_fake(self, pids, *, interval=0.1, duration=0.2, on_sample=None):
        clock = FakeClock()
        result = profile_pids(
            pids,
            interval=interval,
            duration=duration,
            proc_root=self.root,
            ns_per_tick=self.tick_ns,
            monotonic_ns=clock.monotonic_ns,
            sleep=clock.sleep,
            on_sample=on_sample,
        )
        return result, clock

    def test_parse_stat_with_spaces_and_parens_in_comm(self):
        text = _build_stat_text(
            77, "a b (c) d", state="S", utime=12, stime=34,
            starttime=987654, delayacct=5,
        )
        parsed = parse_task_stat(text)
        self.assertEqual(parsed["pid"], 77)
        self.assertEqual(parsed["name"], "a b (c) d")
        self.assertEqual(parsed["state"], "S")
        self.assertEqual(parsed["utime_ticks"], 12)
        self.assertEqual(parsed["stime_ticks"], 34)
        self.assertEqual(parsed["starttime_ticks"], 987654)
        self.assertEqual(parsed["delayacct_ticks"], 5)

    def test_parse_stat_rejects_malformed(self):
        self.assertIsNone(parse_task_stat(""))
        self.assertIsNone(parse_task_stat("123 (x) S 1 2 3"))
        self.assertIsNone(parse_task_stat("notapid (x) S"))

    def test_parse_status_and_schedstat(self):
        status = parse_status_switches(
            "Name:\tx\nvoluntary_ctxt_switches:\t42\n"
            "nonvoluntary_ctxt_switches:\t7\n"
        )
        self.assertEqual(status["voluntary_ctxt_switches"], 42)
        self.assertEqual(status["nonvoluntary_ctxt_switches"], 7)
        missing = parse_status_switches(None)
        self.assertIsNone(missing["voluntary_ctxt_switches"])
        sched = parse_schedstat("1000 250 3\n")
        self.assertEqual(sched, {
            "runtime_ns": 1000, "run_delay_ns": 250, "timeslices": 3,
        })
        self.assertIsNone(parse_schedstat("1000 250\n"))

    def test_cpu_bound_thread_is_not_waiting(self):
        def on_sample(index, snapshot):
            write_task(
                self.root, 42, 42, starttime=500, state="R",
                runtime_ns=index * 100_000_000, vol=index, invol=0,
            )

        write_task(self.root, 42, 42, starttime=500, state="R", runtime_ns=0)
        result, _ = self.run_fake([42], on_sample=on_sample)
        self.assertEqual(result["samples"], 3)
        thread = result["threads"][0]
        self.assertAlmostEqual(thread["cpu_ratio"], 1.0, places=6)
        self.assertAlmostEqual(thread["run_delay_ratio"], 0.0, places=6)
        self.assertAlmostEqual(thread["waiting_ratio"], 0.0, places=6)
        self.assertAlmostEqual(thread["demand_ratio"], 1.0, places=6)
        self.assertIn("cpu_bound", thread["signals"])
        self.assertIn("saturated", thread["signals"])
        self.assertNotIn("mostly_waiting", thread["signals"])
        self.assertEqual(thread["cpu_source"], "schedstat")
        self.assertFalse(thread["ended_early"])

    def test_waiting_thread_separated_from_saturation(self):
        def on_sample(index, snapshot):
            write_task(
                self.root, 43, 43, starttime=500, state="S",
                runtime_ns=0, vol=index * 12, invol=1,
                delayacct=index * 10,  # 10 ticks = 100 ms per interval
            )

        write_task(
            self.root, 43, 43, starttime=500, state="S",
            runtime_ns=0, vol=0, invol=0, delayacct=0,
        )
        result, _ = self.run_fake([43], on_sample=on_sample)
        thread = result["threads"][0]
        self.assertAlmostEqual(thread["cpu_ratio"], 0.0, places=6)
        self.assertAlmostEqual(thread["waiting_ratio"], 1.0, places=6)
        self.assertAlmostEqual(thread["io_blocked_ratio"], 1.0, places=3)
        self.assertEqual(thread["voluntary_switches"], 24)
        self.assertIn("mostly_waiting", thread["signals"])
        self.assertIn("io_blocked", thread["signals"])
        self.assertIn("many_voluntary_switches", thread["signals"])
        self.assertNotIn("cpu_bound", thread["signals"])
        self.assertNotIn("saturated", thread["signals"])

    def test_runnable_queue_delay_is_saturation_not_sleep(self):
        def on_sample(index, snapshot):
            write_task(
                self.root, 44, 44, starttime=500, state="R",
                runtime_ns=index * 60_000_000,
                run_delay_ns=index * 25_000_000,
                timeslices=index,
            )

        write_task(self.root, 44, 44, starttime=500, state="R")
        result, _ = self.run_fake([44], on_sample=on_sample)
        thread = result["threads"][0]
        self.assertAlmostEqual(thread["cpu_ratio"], 0.6, places=6)
        self.assertAlmostEqual(thread["run_delay_ratio"], 0.25, places=6)
        self.assertAlmostEqual(thread["demand_ratio"], 0.85, places=6)
        self.assertAlmostEqual(thread["waiting_ratio"], 0.15, places=6)
        self.assertEqual(thread["timeslices"], 2)
        self.assertIn("saturated", thread["signals"])
        self.assertIn("runnable_queue_wait", thread["signals"])
        self.assertNotIn("cpu_bound", thread["signals"])
        self.assertNotIn("mostly_waiting", thread["signals"])

    def test_disappearing_thread_keeps_totals(self):
        def on_sample(index, snapshot):
            write_task(
                self.root, 7, 7, starttime=100, state="R",
                runtime_ns=index * 50_000_000,
            )
            if index < 2:
                write_task(
                    self.root, 7, 8, starttime=101, state="R",
                    runtime_ns=index * 50_000_000,
                )
            else:
                remove_task(self.root, 7, 8)

        write_task(self.root, 7, 7, starttime=100)
        write_task(self.root, 7, 8, starttime=101)
        result, _ = self.run_fake([7], on_sample=on_sample)
        by_tid = {t["tid"]: t for t in result["threads"]}
        self.assertEqual(set(by_tid), {7, 8})
        gone = by_tid[8]
        self.assertTrue(gone["ended_early"])
        self.assertAlmostEqual(gone["cpu_seconds"], 0.05, places=6)
        self.assertFalse(by_tid[7]["ended_early"])
        self.assertEqual(result["pids_missing"], [])

    def test_pid_reuse_and_counter_reset_do_not_mix(self):
        def on_sample(index, snapshot):
            if index == 1:
                # Reuse the same PID/TID with a new starttime and counters.
                write_task(
                    self.root, 9, 9, name="new", starttime=200,
                    runtime_ns=0, state="R",
                )
            elif index >= 2:
                write_task(
                    self.root, 9, 9, name="new", starttime=200,
                    runtime_ns=50_000_000, state="R",
                )

        write_task(self.root, 9, 9, name="old", starttime=100, runtime_ns=0)
        result, _ = self.run_fake([9], on_sample=on_sample)
        starts = sorted(t["starttime_ticks"] for t in result["threads"])
        self.assertEqual(starts, [100, 200])
        old = next(t for t in result["threads"] if t["starttime_ticks"] == 100)
        new = next(t for t in result["threads"] if t["starttime_ticks"] == 200)
        self.assertTrue(old["ended_early"])
        self.assertAlmostEqual(old["cpu_seconds"], 0.0, places=9)
        self.assertAlmostEqual(new["cpu_seconds"], 0.05, places=6)
        self.assertFalse(new["ended_early"])
        process = result["processes"]["9"]
        self.assertTrue(process["pid_reused"])
        self.assertEqual(process["process_starttime_ticks"], [100, 200])
        self.assertEqual(process["threads_seen"], 2)

    def test_same_identity_counter_reset_is_clamped(self):
        def on_sample(index, snapshot):
            runtime = 100_000_000 if index == 1 else 50_000_000
            write_task(self.root, 10, 10, starttime=100, runtime_ns=runtime)

        write_task(self.root, 10, 10, starttime=100, runtime_ns=100_000_000)
        result, _ = self.run_fake(
            [10], interval=0.1, duration=0.2, on_sample=on_sample
        )
        thread = result["threads"][0]
        self.assertGreaterEqual(thread["counter_resets"], 1)
        self.assertAlmostEqual(thread["cpu_seconds"], 0.0, places=9)

    def test_stat_ticks_fallback_without_schedstat_or_status(self):
        def on_sample(index, snapshot):
            write_task(
                self.root, 11, 11, starttime=100, state="R",
                utime=index * 10, write_schedstat=False, write_status=False,
            )

        write_task(
            self.root, 11, 11, starttime=100, state="R",
            utime=0, write_schedstat=False, write_status=False,
        )
        result, _ = self.run_fake([11], on_sample=on_sample)
        thread = result["threads"][0]
        self.assertEqual(thread["cpu_source"], "stat_ticks")
        self.assertAlmostEqual(thread["cpu_ratio"], 1.0, places=6)
        self.assertIsNone(thread["run_delay_ratio"])
        self.assertIsNone(thread["run_delay_seconds"])
        self.assertIsNone(thread["voluntary_switches"])
        self.assertIsNone(thread["switches_per_second"])

    def test_missing_pid_reported_and_tolerated(self):
        write_task(self.root, 12, 12, starttime=100, runtime_ns=0)
        result, _ = self.run_fake([12, 999999], interval=0.05, duration=0.1)
        self.assertEqual(result["pids_requested"], [12, 999999])
        self.assertEqual(result["pids_missing"], [999999])
        self.assertFalse(result["processes"]["999999"]["present"])
        self.assertEqual(result["processes"]["999999"]["threads_seen"], 0)
        self.assertTrue(result["processes"]["12"]["present"])

    def test_single_snapshot_has_no_ratios(self):
        write_task(self.root, 13, 13, starttime=100, runtime_ns=5000)
        result, _ = self.run_fake([13], duration=0.0)
        self.assertEqual(result["samples"], 1)
        thread = result["threads"][0]
        self.assertEqual(thread["samples"], 1)
        self.assertIsNone(thread["cpu_ratio"])
        self.assertIsNone(thread["waiting_ratio"])
        self.assertEqual(thread["cpu_seconds"], 0.0)
        self.assertFalse(thread["ended_early"])

    def test_process_aggregation_sums_threads(self):
        def on_sample(index, snapshot):
            for tid in (20, 21):
                write_task(
                    self.root, 20, tid, starttime=100 + tid,
                    runtime_ns=index * 50_000_000,
                    run_delay_ns=index * 35_000_000,
                )

        write_task(self.root, 20, 20, starttime=120, runtime_ns=0)
        write_task(self.root, 20, 21, starttime=121, runtime_ns=0)
        result, _ = self.run_fake([20], on_sample=on_sample)
        process = result["processes"]["20"]
        self.assertEqual(process["threads_seen"], 2)
        # Two threads each using 50% of a core => 1.0 core over the window.
        self.assertAlmostEqual(process["cpu_cores"], 1.0, places=6)
        self.assertAlmostEqual(process["run_delay_cores"], 0.7, places=6)
        self.assertEqual(process["saturated_threads"], 2)
        self.assertEqual(process["queue_waiting_threads"], 2)

    def test_cli_json_with_synthetic_proc(self):
        import io
        from contextlib import redirect_stdout

        write_task(self.root, 30, 30, starttime=100, runtime_ns=0)
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = main([
                "30", "--samples", "2", "--interval", "0.001",
                "--proc-root", self.root,
            ])
        self.assertEqual(rc, 0)
        parsed = json.loads(buf.getvalue())
        self.assertEqual(parsed["schema"], "alr-profile-threads/1")
        self.assertEqual(parsed["pids_requested"], [30])
        self.assertEqual(parsed["samples"], 2)
        self.assertEqual(len(parsed["threads"]), 1)

    def test_cli_usage_errors(self):
        import io
        from contextlib import redirect_stderr

        err = io.StringIO()
        with redirect_stderr(err):
            self.assertEqual(main([]), 2)
            self.assertEqual(
                main(["1", "--duration", "1", "--samples", "2"]), 2
            )
            self.assertEqual(main(["1", "--interval", "0"]), 2)
        self.assertIn("at least one PID", err.getvalue())

    def test_real_proc_smoke(self):
        if not os.path.isdir("/proc/self/task"):
            self.skipTest("/proc not available")
        result = profile_pids(
            [os.getpid()], interval=0.005, samples=2,
            proc_root="/proc",
        )
        self.assertEqual(result["samples"], 2)
        self.assertTrue(result["threads"])
        self.assertTrue(any(t["tid"] == os.getpid() for t in result["threads"]))


if __name__ == "__main__":
    raise SystemExit(main())
