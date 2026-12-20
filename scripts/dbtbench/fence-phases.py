#!/usr/bin/env python3
"""Summarize complete Vulkan profiler intervals inside benchdriver phases."""
import argparse
import json
from pathlib import Path
import re

INTERVAL = re.compile(r"^alr-vk: ([0-9.]+) ms, (\d+) calls, .* replies=(\d+) ")
WAIT = re.compile(r"^alr-fence: end_ns=(\d+) source=(present|other) count=(\d+) "
                  r"wall_ms=([0-9.]+) cpu_ms=([0-9.]+) peak_ms=([0-9.]+)")


def summarize(lines, phase):
    lo, hi = phase["start_monotonic"], phase["end_monotonic"]
    totals = {}
    interval = None
    for line in lines:
        m = INTERVAL.match(line)
        if m:
            interval = m.groups()
            continue
        m = WAIT.match(line)
        if not m or not interval:
            continue
        stamp, source, count, wall, cpu, peak = m.groups()
        duration, calls, replies = interval
        end = int(stamp) / 1e9
        if end > hi or end - float(duration) / 1000 < lo:
            continue
        t = totals.setdefault(source, dict(count=0, wall_ms=0., cpu_ms=0., peak_ms=0.,
                                          intervals=0, calls=0, replies=0))
        t["intervals"] += 1
        t["count"] += int(count)
        t["wall_ms"] += float(wall)
        t["cpu_ms"] += float(cpu)
        t["peak_ms"] = max(t["peak_ms"], float(peak))
        # The calls/replies totals cover all commands in this interval.
        # Do not add them across wait categories.
        t["calls"] += int(calls)
        t["replies"] += int(replies)
    for t in totals.values():
        if t["count"]:
            t["mean_ms"] = t["wall_ms"] / t["count"]
            t["mean_cpu_ms"] = t["cpu_ms"] / t["count"]
    return totals


def analyze(directory):
    metrics = json.loads((directory / "metrics.json").read_text())
    lines = (directory / "run.log").read_text(errors="replace").splitlines()
    if metrics["exit"] != 0 or "PlayerLoaded sent" not in (directory / "latest.log").read_text(errors="replace"):
        raise ValueError("Incomplete gameplay run")
    result = {"env": metrics["env"]}
    for phase in ("still", "motion"):
        data = metrics[phase]
        result[phase] = {k: data[k] for k in ("start_monotonic", "end_monotonic", "fps", "presented")}
        result[phase]["waits"] = summarize(lines, data)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    print(json.dumps(analyze(parser.parse_args().directory), indent=2))
