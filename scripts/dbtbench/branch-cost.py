#!/usr/bin/env python3
"""Time matched ARM64 branch variants and count helpers in QEMU's TCG dump."""
import argparse
import json
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile


def run(qemu, binary, rounds):
    models = ["cortex-a76", "max", "cortex-a710", "cortex-a78ae"]
    result = {model: {"samples_ns": {}} for model in models}
    for i in range(rounds):
        offset = i % len(models)
        for model in models[offset:] + models[:offset]:
            out = subprocess.check_output([qemu, "-cpu", model, binary], text=True, timeout=20)
            rows = re.findall(r"^([a-z-]+) +checksum=500000500000 ns=(\d+)$", out, re.M)
            if len(set(name for name, _ in rows)) != 4:
                raise ValueError("Unexpected checksum or missing branch timing")
            for name, elapsed in rows:
                result[model]["samples_ns"].setdefault(name, []).append(int(elapsed))
    with tempfile.TemporaryDirectory() as tmp:
        log = Path(tmp) / "ops"
        for model, data in result.items():
            data["median_ns"] = {key: median(values) for key, values in data["samples_ns"].items()}
            subprocess.run([qemu, "-cpu", model, "-d", "op", "-D", log, binary],
                           check=True, stdout=subprocess.DEVNULL, timeout=20)
            # Static occurrences in the translation dump, not runtime invocations.
            data["translated_helpers"] = sorted(set(re.findall(r"call (guarded_page_\w+),", log.read_text())))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("qemu")
    parser.add_argument("binary")
    parser.add_argument("--rounds", type=int, default=8)
    args = parser.parse_args()
    if args.rounds <= 0:
        parser.error("rounds must be positive")
    print(json.dumps(run(args.qemu, args.binary, args.rounds), indent=2))
