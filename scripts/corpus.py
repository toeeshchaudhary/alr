#!/usr/bin/env python3
"""App-corpus pass rate for ALR: run every pinned non-Google APK, score each, compare with the last run.

Per app it records:
  launch  - the manager reached Activity.performCreate
  frame   - at least one frame rendered and the last one is not blank
  alive   - no crash (Java fatal, native fatal signal, MiniRuntime failure) before the exit timer
and the first failure seen: crash exception, then missing services, then failing syscalls (errno text
in logcat). Unanswered framework calls ("<svc> unhandled <method>") are listed as service gaps.

Usage: scripts/corpus.py [--secs 20] [--only SUBSTR] [--apks DIR] [--out DIR]
Runs are sequential (they share the sysroot); refuses to start while another `alr framework` runs.
"""
import argparse, json, os, re, shutil, subprocess, sys, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUNNER = ROOT / "alr/tachyon/nb/e2e/torch.sh"
SYS = Path(os.environ.get("ALR_ANDROID_SYSROOT", Path.home() / ".cache/alr/android16/sysroot"))
GOOGLE = ("com.google.", "com.android.vending")
# Per-package launch overrides (documented in plan/NEXT.md: Torch's manifest launcher is CrashReport).
OVERRIDES = {"com.torchclient.game": {"ACTIVITY": "android.app.NativeActivity"}}

CRASH = re.compile(r"FATAL EXCEPTION|MiniRuntime failed|Fatal signal \d+|ANR in |has died")
EXC = re.compile(r"\b((?:[a-z]\w*\.)+[A-Z]\w*(?:Exception|Error))\b(:[^\n]{0,160})?")
NOSVC = re.compile(r"No service published for: (\S+)")
ERRNO = re.compile(r"(Function not implemented|Operation not permitted|Permission denied|Bad system call)")
# Environment noise, not app failures: SELinux labels on the property area, the native bridge's
# /proc/cpuinfo bind-mount (no mount privilege; arm64 code sees the host cpuinfo).
BENIGN = re.compile(r"setxattr failed to set context|as /proc/cpuinfo")
UNHANDLED = re.compile(r"ALRMini\s+(\S+) unhandled (\w+)")


def decode(raw: bytes) -> str:
    text = raw.replace(b"\0", b" ").decode("utf-8", "replace")
    return re.sub(r"\x1b\[[0-9;]*m", "", text)


def blank(path: Path, size):
    """True/False for a blank/non-blank frame, None when the frame cannot be read."""
    try:
        from PIL import Image
        if path.suffix == ".rgba":
            w, h = size
            im = Image.frombytes("RGBA", (w, h), path.read_bytes()[: w * h * 4])
        else:
            im = Image.open(path)
        colours = im.convert("RGB").resize((180, 400)).getcolors(64)
        return colours is not None and len(colours) < 3
    except Exception:
        return None


def package_of(apk: Path) -> str:
    return re.sub(r"_\d+$", "", apk.stem)


def run_one(apk: Path, secs: int, outdir: Path) -> dict:
    pkg = package_of(apk)
    env = dict(os.environ, SECS=str(secs), ALR_EXIT_SECONDS=str(secs), TIMEOUT=str(secs + 150),
               TAIL="100000", WIDTH="4000", LOGTAIL="400")
    env.update(OVERRIDES.get(pkg, {}))
    logs = SYS / "data/fw-logs.txt"
    if logs.exists():
        logs.unlink()
    t0 = time.time()
    proc = subprocess.run([str(RUNNER), str(apk)], env=env, capture_output=True, text=True, errors="replace")
    out = proc.stdout + proc.stderr
    log = decode(logs.read_bytes()) if logs.exists() else ""
    (outdir / f"{pkg}.out.txt").write_text(out)
    (outdir / f"{pkg}.log.txt").write_text(log)

    r = {"package": pkg, "apk": apk.name, "seconds": round(time.time() - t0, 1)}
    r["launch"] = "activity launched:" in out
    frames = len(re.findall(r"ALRMini\s+rendered frame", log))
    m = re.search(r"rendered frame: (\S+) \((\d+)x(\d+)", out)
    shown = None
    if m and Path(m.group(1)).exists():
        src = Path(m.group(1))
        dst = outdir / f"{pkg}{src.suffix}"
        shutil.copy(src, dst)
        shown = blank(dst, (int(m.group(2)), int(m.group(3))))
    r["frames"] = frames
    r["frame_blank"] = shown
    r["frame"] = frames > 0 and shown is not True
    crash = CRASH.search(log) or CRASH.search(out)
    finished = "exit timer fired" in log or "window closed" in log
    r["alive"] = r["launch"] and not crash and finished

    first = None
    if crash:
        tail = (log if CRASH.search(log) else out)[crash.start(): crash.start() + 4000]
        e = EXC.search(tail)
        first = "crash: " + (e.group(1) + (e.group(2) or "") if e else crash.group(0))
    services = list(dict.fromkeys(NOSVC.findall(log)))
    errnos = list(dict.fromkeys(f"{m.group(0)}: {line.strip()[-120:]}" for line in log.splitlines()
                                for m in [ERRNO.search(line)] if m and not BENIGN.search(line)))
    if first is None and not r["launch"]:
        e = EXC.search(out) or EXC.search(log)
        first = "no launch: " + (e.group(1) + (e.group(2) or "") if e else "see out.txt")
    if first is None and services:
        first = "service: " + services[0]
    if first is None and errnos:
        first = "syscall: " + errnos[0]
    r["first_failure"] = first
    r["missing_services"] = services
    r["unhandled"] = sorted({f"{s}.{m}" for s, m in UNHANDLED.findall(log)})
    r["errno_text"] = errnos
    r["pass"] = r["launch"] and r["frame"] and r["alive"]
    return r


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--apks", type=Path, default=Path.home() / ".cache/alr/apks")
    ap.add_argument("--secs", type=int, default=20)
    ap.add_argument("--only", default="")
    ap.add_argument("--out", type=Path, default=None)
    a = ap.parse_args()

    busy = subprocess.run(["pgrep", "-f", "target/debug/alr framework"], capture_output=True, text=True).stdout.split()
    if busy:
        sys.exit(f"corpus: another alr framework run is active (pids {' '.join(busy)}); not starting")
    apks = sorted(p for p in a.apks.glob("*.apk")
                  if not package_of(p).startswith(GOOGLE) and a.only in p.name)
    base = Path.home() / ".cache/alr/corpus"
    outdir = a.out or base / time.strftime("%Y%m%d-%H%M%S")
    outdir.mkdir(parents=True, exist_ok=True)
    prev = None
    if (base / "latest/summary.json").exists():
        prev = {r["package"]: r for r in json.loads((base / "latest/summary.json").read_text())["apps"]}

    results = []
    for apk in apks:
        print(f"... {apk.name}", file=sys.stderr, flush=True)
        r = run_one(apk, a.secs, outdir)
        results.append(r)
        mark = lambda b: "yes" if b else "NO "
        was = prev.get(r["package"], {}).get("pass") if prev else None
        delta = "" if was is None or was == r["pass"] else ("  << REGRESSED" if was else "  >> fixed")
        print(f"{r['package']:40} launch {mark(r['launch'])} frame {mark(r['frame'])} "
              f"alive {mark(r['alive'])}  {r['first_failure'] or ''}{delta}", flush=True)

    passed = sum(r["pass"] for r in results)
    summary = {"time": time.strftime("%Y-%m-%dT%H:%M:%S"), "secs": a.secs, "passed": passed,
               "total": len(results), "apps": results}
    (outdir / "summary.json").write_text(json.dumps(summary, indent=1))
    gaps = {}
    for r in results:
        for g in r["unhandled"] + [f"missing:{s}" for s in r["missing_services"]]:
            gaps[g] = gaps.get(g, 0) + 1
    print(f"\npass rate: {passed}/{len(results)}   results: {outdir}")
    print("service gaps (apps hitting each):")
    for g, n in sorted(gaps.items(), key=lambda kv: (-kv[1], kv[0]))[:25]:
        print(f"  {n:2}  {g}")
    if not a.only and not a.out:
        latest = base / "latest"
        if latest.is_symlink() or latest.exists():
            latest.unlink()
        latest.symlink_to(outdir.name)


if __name__ == "__main__":
    main()
