#!/usr/bin/env python3
"""Frame benchmark for ordinary apps: the same swipes in every app, headless, one app at a time.

For each app: launch to first frame, cost of the first draw, mean cost of a draw while swiping (all from
ALR_DEBUG_DECOR), and from the published frames fps, p95 and p99 of the time between frames during a swipe.
"gpu_ms" is the time from a draw to its picture when the GPU draws (ALR_GPU_UI=1), "cpu" the cores in use while swiping.
A swipe that changes nothing on screen gives no frames; "moving" counts the swipes that did.

Usage: scripts/app-frames.py [--alr BIN] [--runs N] [--secs S] [--installed] [--json FILE] APK...
The sysroot and caches come from the usual ALR_* variables. Point them at a private copy, not at the one you
use: runs there would collide with your apps. To compare two builds, alternate them and leave the PC alone.
"""
import argparse, json, math, os, re, signal, statistics, struct, subprocess, sys, threading, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SYS = Path(os.environ.get("ALR_ANDROID_SYSROOT", Path.home() / ".cache/alr/android16/sysroot"))
DECOR = re.compile(r"decor: (\d+) drawn, \d+ new, \d+ full in \d+ ms, mean ([\d.]+) ms, worst ([\d.]+)")
SHOWN = re.compile(r"gpu ui: (\d+) shown, mean ([\d.]+) ms")
FAILED = re.compile(r"FATAL EXCEPTION|MiniRuntime failed|Fatal signal \d+")


def percentile(values, pct):
    values = sorted(values)
    return values[max(1, math.ceil(pct / 100 * len(values))) - 1] if values else None


def cpu_time(root):
    """Seconds of processor time used so far by a process and everything it started."""
    parents, times = {}, {}
    for p in Path("/proc").glob("[0-9]*/stat"):
        try:
            f = p.read_text().rsplit(") ", 1)[1].split()
        except OSError:
            continue
        pid = int(p.parent.name)
        parents[pid], times[pid] = int(f[1]), (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
    def ours(pid):
        while pid in parents and pid != root:
            pid = parents[pid]
        return pid == root
    return sum(t for pid, t in times.items() if ours(pid))


MOVES = 250  # touch moves per second, as a mouse or a good touch screen sends them


def swipe(events, step):
    """Up, down, left, right in turn: lists scroll, pages turn, and the app ends up where it was."""
    line = [(360, y) for y in range(1200, 500, -8)] if step % 4 < 2 else [(x, 800) for x in range(620, 100, -6)]
    if step % 2:
        line.reverse()
    with open(events, "ab", 0) as f:
        start = time.time()
        for i, (x, y) in enumerate(line):
            f.write(struct.pack(">BBHH", 2, 0 if i == 0 else 2, x, y))
            time.sleep(1 / MOVES)
        f.write(struct.pack(">BBHH", 2, 1, *line[-1]))
        time.sleep(0.3)  # the fling
    return start, time.time()


def package(alr, apk):
    """Install the app in this ALR_ROOT if it is not there, compiled code included."""
    name = json.loads(subprocess.run([alr, "inspect", str(apk), "--json"], check=True, capture_output=True).stdout)["package"]
    listed = subprocess.run([alr, "list", "--json"], check=True, capture_output=True, text=True).stdout
    if f'"{name}"' not in listed:
        subprocess.run([alr, "install", str(apk)], check=True, stdout=subprocess.DEVNULL)
    if os.environ.get("ALR_COMPILE") != "0":
        subprocess.run([alr, "__compile", name], check=True)
    return name


def run(alr, apk, secs, installed=False):
    node = SYS.stat()
    frames = Path(f"/dev/shm/alr-frames-{os.getuid()}-{node.st_dev}-{node.st_ino}")
    picture, stamps, stop = frames / "frame.rgba", [], threading.Event()
    env = dict(os.environ, ALR_FORCE_INTERACTIVE="1", ALR_DEBUG_DECOR="1", ALR_NO_PICTURE="1",
               ALR_EXIT_SECONDS=str(secs + 60), ALR_BEST_EFFORT_PRIORITY="1")
    command = ([alr, "run", package(alr, apk), "--engine", "framework"] if installed
               else [alr, "framework", "activity", "--sysroot", str(SYS), str(apk)])
    begin = time.time()

    def watch():  # every frame is a new file, so its number says when one arrived
        last = None
        while not stop.is_set():
            try:
                s = picture.stat()
                if s.st_mtime > begin and s.st_ino != last:
                    last = s.st_ino
                    stamps.append(time.time())
            except OSError:
                pass
            time.sleep(0.001)

    watcher = threading.Thread(target=watch)
    proc = subprocess.Popen(command + ["--no-window", "--seconds", str(secs + 60)], cwd=ROOT, env=env, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, start_new_session=True)
    watcher.start()
    swipes = []
    try:
        while proc.poll() is None and not stamps and time.time() - begin < 30:
            time.sleep(0.01)
        ready = time.time()
        time.sleep(2)
        since, used = time.time(), cpu_time(proc.pid)
        while proc.poll() is None and stamps and time.time() - ready < secs:
            swipes.append(swipe(frames / "input.events", len(swipes)))
        alive = proc.poll() is None
        cpu = (cpu_time(proc.pid) - used) / (time.time() - since) if alive and swipes else None  # 1.0: one core
    finally:
        stop.set()
        watcher.join()
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(3)
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
    log = (SYS / "data/fw-logs.txt").read_bytes().replace(b"\0", b" ").decode("utf-8", "replace")
    shown = [(int(n), float(ms)) for n, ms in SHOWN.findall(log) if int(n) > 5]
    draws = [(int(n), float(mean), float(worst)) for n, mean, worst in DECOR.findall(log)]
    busy = [d for d in draws[1:] if d[0] > 20]
    gaps, moving = [], 0
    for a, b in swipes:
        seen = [t for t in stamps if a <= t <= b]
        if len(seen) > 5:
            moving += 1
            gaps += [1000 * (y - x) for x, y in zip(seen, seen[1:])]
    # Not every app draws until the end of a fling: a gap this long is the picture standing still.
    gaps = [g for g in gaps if g < 250]
    return {
        "launch_s": stamps[0] - begin if stamps else None,
        "first_draw_ms": draws[0][2] if draws else None,
        "draw_ms": sum(n * m for n, m, _ in busy) / sum(n for n, _, _ in busy) if busy else None,
        "gpu_ms": sum(n * m for n, m in shown) / sum(n for n, _ in shown) if shown else None,
        "cpu": cpu,
        "fps": 1000 / statistics.mean(gaps) if gaps else None,
        "p95_ms": percentile(gaps, 95), "p99_ms": percentile(gaps, 99),
        "moving": f"{moving}/{len(swipes)}",
        "ok": alive and not FAILED.search(log),
        "boot_image": "imageless" not in log,
        "late_frame_errors": log.count("synthetic frame failed"),
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("apks", nargs="+", type=Path)
    ap.add_argument("--alr", default=str(ROOT / "alr/target/release/alr"))
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("--secs", type=int, default=6, help="seconds of swiping per run")
    ap.add_argument("--installed", action="store_true", help="install the apps in ALR_ROOT and run them compiled "
                    "(ALR_COMPILE=0: not compiled)")
    ap.add_argument("--json", type=Path)
    a = ap.parse_args()
    if subprocess.run(["pgrep", "-f", "alr (run|framework)"], capture_output=True).stdout:
        sys.exit("app-frames: another app is running on ALR; its load would be in the numbers")
    results = []
    show = lambda v: "-" if v is None else f"{v:.2f}" if isinstance(v, float) else str(v)
    for apk in a.apks:
        for _ in range(a.runs):
            r = {"app": re.sub(r"_\d+$", "", apk.stem), **run(a.alr, apk.resolve(), a.secs, a.installed)}
            results.append(r)
            print("  ".join(f"{k} {show(v)}" for k, v in r.items()), flush=True)
    if a.json:
        a.json.write_text(json.dumps(results, indent=1))
    sys.exit(0 if all(r["ok"] for r in results) else 1)


if __name__ == "__main__":
    main()
