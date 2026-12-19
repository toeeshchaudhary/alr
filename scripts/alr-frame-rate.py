#!/usr/bin/env python3
"""Measure actual atomic frame.rgba replacements via Linux inotify."""
import argparse
import ctypes
import ctypes.util
import json
import math
import os
import select
import struct
import sys
import time

IN_MOVED_TO = 0x00000080
IN_CLOEXEC = 0o2000000
IN_NONBLOCK = 0o4000
EVENT_HDR = struct.Struct("iIII")  # wd, mask, cookie, len


def percentile(sorted_vals, pct):
    if not sorted_vals:
        return 0.0
    # Nearest-rank percentile.
    rank = max(1, math.ceil(pct / 100.0 * len(sorted_vals)))
    return sorted_vals[min(rank, len(sorted_vals)) - 1]


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("path", help="frame.rgba file, or its parent directory")
    ap.add_argument("--seconds", type=float, default=10.0, help="measurement window")
    ap.add_argument("--json", action="store_true", help="emit machine-readable frame statistics")
    args = ap.parse_args()

    if not math.isfinite(args.seconds) or args.seconds <= 0:
        ap.error("--seconds must be positive and finite")
    target = os.path.abspath(args.path)
    if os.path.isdir(target):
        directory = target
        name = "frame.rgba"
    else:
        directory = os.path.dirname(target) or "."
        name = os.path.basename(target)

    libc = ctypes.CDLL(ctypes.util.find_library("c"), use_errno=True)
    libc.inotify_init1.argtypes = [ctypes.c_int]
    libc.inotify_init1.restype = ctypes.c_int
    libc.inotify_add_watch.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_uint32]
    libc.inotify_add_watch.restype = ctypes.c_int

    ifd = libc.inotify_init1(IN_NONBLOCK | IN_CLOEXEC)
    if ifd < 0:
        sys.exit("inotify_init1 failed: %s" % os.strerror(ctypes.get_errno()))
    wd = libc.inotify_add_watch(ifd, directory.encode(), IN_MOVED_TO)
    if wd < 0:
        sys.exit("inotify_add_watch(%s) failed: %s"
                 % (directory, os.strerror(ctypes.get_errno())))

    stamps = []
    coalesced_reads = 0
    start = time.monotonic()
    deadline = start + args.seconds
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            break
        ready, _, _ = select.select([ifd], [], [], remaining)
        if not ready:
            break
        try:
            buf = os.read(ifd, 65536)
        except BlockingIOError:
            continue
        previous_count = len(stamps)
        off = 0
        while off + EVENT_HDR.size <= len(buf):
            _, mask, _, length = EVENT_HDR.unpack_from(buf, off)
            if mask & 0x4000:  # IN_Q_OVERFLOW
                sys.exit("inotify overflow, sample invalid")
            off += EVENT_HDR.size
            raw = buf[off:off + length]
            off += length
            evname = raw.split(b"\0", 1)[0].decode("utf-8", "replace")
            if mask & IN_MOVED_TO and evname == name:
                stamps.append(time.monotonic())

        if len(stamps) - previous_count > 1:
            coalesced_reads += 1

    elapsed = time.monotonic() - start
    os.close(ifd)

    n = len(stamps)
    fps = n / elapsed if elapsed > 0 else 0.0
    intervals = sorted((b - a) * 1000.0 for a, b in zip(stamps, stamps[1:]))

    # Multiple events from one read share a wakeup, so their individual
    # timestamps can distort percentiles even when the count is correct.
    if args.json:
        print(json.dumps({
            "file": os.path.join(directory, name),
            "count": n,
            "elapsed_seconds": round(elapsed, 4),
            "fps": round(fps, 2),
            "median_ms": round(percentile(intervals, 50), 3) if intervals else None,
            "p95_ms": round(percentile(intervals, 95), 3) if intervals else None,
            "p99_ms": round(percentile(intervals, 99), 3) if intervals else None,
            "coalesced_reads": coalesced_reads,
        }))
        return
    if coalesced_reads:
        print(f"Timing warning: {coalesced_reads} reads contained multiple frames", file=sys.stderr)

    def fmt(ms):
        return "%7.2f ms" % ms if intervals else "     n/a"

    print("file:     %s" % os.path.join(directory, name))
    print("count:    %d over %.3f s" % (n, elapsed))
    print("fps:      %.2f" % fps)
    print("median:   %s" % fmt(percentile(intervals, 50)))
    print("p95:      %s" % fmt(percentile(intervals, 95)))
    print("p99:      %s" % fmt(percentile(intervals, 99)))


if __name__ == "__main__":
    main()
