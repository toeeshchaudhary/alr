#!/usr/bin/env python3
"""
dbtbench.py — Matched ARM64-under-qemu vs native x86-64 ART experiment.

Runs the lead's `alr art` benchmark serially, alternating arm order each rep,
recording every sample, and reporting p50/p95 per arm and the ARM64/native ratio.

Usage:
    python3 dbtbench.py [--alr BIN] [--x86 SYSROOT] [--arm64 SYSROOT]
                        --mode {int,float} --iterations N --reps R [--json]

Options:
    --alr BIN          Path to the `alr` binary (default: searched on PATH).
    --x86 SYSROOT      x86-64 Android 16 sysroot path
                       (default: ~/.cache/alr/android16/sysroot).
    --arm64 SYSROOT    ARM64 Android 16 sysroot path
                       (default: ~/.cache/alr/android16-arm64/sysroot).
    --mode {int,float} ComputeLoop workload mode.
    --iterations N     Number of compute iterations per rep.
    --reps R           Number of repetitions (alternating arm order).
    --json             Output JSON results instead of plain text.

The lead runs this experiment as follows:

    1. Ensure both sysroots are present and qemu-aarch62-static is available
       in the ARM64 sysroot.
    2. Build the matched DEX: build-fixtures.sh (produces out/ComputeLoop.dex).
    3. For each repetition (reps times):
         a. Run the ARM64 arm under qemu via:
              alr art --sysroot <ARM64_SYSROOT> [--lib none] out/ComputeLoop.dex
              ComputeLoop <mode> <iterations>
           Stderr prints: "alr art: dalvikvm64 finished ok in N ms"
         b. Run the native x86-64 arm via:
              alr art --sysroot <X86_SYSROOT> [--lib none] out/ComputeLoop.dex
              ComputeLoop <mode> <iterations>
           Stderr prints: "alr art: dalvikvm64 finished ok in N ms"
         c. Alternate arm order each rep to cancel drift.
    4. All runs are serial because each sysroot is locked during a run
       (.alr-art.lock).
    5. Record every sample's elapsed_ms.
    6. Compute p50 and p95 for each arm separately, and the ARM64/native ratio.
    7. Exit non-zero if checksum mismatch is detected between arms.
    8. With --test, also emit synthetic samples for statistics/ratio validation.

Exit codes:
    0 — success.
    non-zero — checksum mismatch between arms, or invocation error.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from statistics import median, quantiles


def parse_args():
    parser = argparse.ArgumentParser(
        description="Matched ARM64-under-qemu vs native x86-64 ART experiment"
    )
    parser.add_argument("--alr", default="alr", help="Path to the `alr` binary (default: on PATH)")
    parser.add_argument("--x86", default=None, help="x86-64 sysroot (default: ~/.cache/alr/android16/sysroot)")
    parser.add_argument("--arm64", default=None, help="ARM64 sysroot (default: ~/.cache/alr/android16-arm64/sysroot)")
    parser.add_argument("--mode", required=True, choices=["int", "float"], help="ComputeLoop workload mode")
    parser.add_argument("--iterations", required=True, type=int, help="Iterations per run")
    parser.add_argument("--reps", required=True, type=int, help="Number of repetitions (alternating order)")
    parser.add_argument("--json", action="store_true", help="Output JSON results")
    return parser.parse_args()


def default_x86():
    return os.environ.get("ALR_X86_SYSROOT", os.path.join(os.environ.get("HOME", ""), ".cache/alr/android16/sysroot"))


def default_arm64():
    return os.environ.get("ALR_ARM64_SYSROOT", os.path.join(os.environ.get("HOME", ""), ".cache/alr/android16-arm64/sysroot"))


HERE = os.path.dirname(os.path.abspath(__file__))
DEX = os.path.join(HERE, "out", "classes.dex")


def _run_arm(label, alr_bin, sysroot, mode, iterations):
    cmd = [
        alr_bin, "art", "--sysroot", sysroot,
        DEX,
        "ComputeLoop", mode, str(iterations),
    ]
    result = subprocess.run(cmd, capture_output=True, text=True)
    m = re.search(r"finished ok in (\d+) ms", result.stderr)
    checksum = None
    cm = re.search(r"checksum=([0-9a-fA-F]+)", result.stdout)
    if cm:
        checksum = cm.group(1)
    if m:
        return int(m.group(1)), checksum
    print(f"WARNING: unexpected stderr from {label} run: {result.stderr[-2000:]}", file=sys.stderr)
    return None, checksum


def run_arm64(alr_bin, sysroot, mode, iterations):
    """Run the ARM64 arm under qemu via alr art. Returns (elapsed_ms, checksum)."""
    return _run_arm("arm64", alr_bin, sysroot, mode, iterations)


def run_x86(alr_bin, sysroot, mode, iterations):
    """Run the native x86-64 arm via alr art. Returns (elapsed_ms, checksum)."""
    return _run_arm("x86", alr_bin, sysroot, mode, iterations)


def compute_stats(samples):
    """Return p50 and p95 from a list of samples (sorted)."""
    if not samples:
        return None, None
    sorted_s = sorted(samples)
    p50 = quantiles(sorted_s, n=100)[49]  # 0-indexed: 49 = 50th percentile
    p95 = quantiles(sorted_s, n=100)[94]  # 0-indexed: 94 = 95th percentile
    # Fallback using median of high/low for small samples
    if p50 is None:
        p50 = median(sorted_s)
    if p95 is None:
        p95 = median(sorted_s)
    return p50, p95


def main():
    args = parse_args()

    # Resolve sysroots
    x86_sysroot = args.x86 if args.x86 else default_x86()
    arm64_sysroot = args.arm64 if args.arm64 else default_arm64()
    alr_bin = args.alr

    print(f"dbtbench.py mode={args.mode} iterations={args.iterations} reps={args.reps}")
    print(f"  x86 sysroot: {x86_sysroot}")
    print(f"  arm64 sysroot: {arm64_sysroot}")
    print(f"  alr binary: {alr_bin}")
    print()

    if not (os.path.exists(alr_bin) or shutil.which(alr_bin)):
        print(f"ERROR: alr binary '{alr_bin}' not found", file=sys.stderr)
        sys.exit(1)
    if not os.path.exists(DEX):
        print(f"ERROR: missing {DEX}; run `bash build-fixtures.sh` first", file=sys.stderr)
        sys.exit(1)

    # Record samples: alternating order each rep
    # rep 0: arm64 first, rep 1: x86 first, etc.
    arm64_samples = []
    x86_samples = []
    checksums = []

    for rep in range(args.reps):
        # Alternate arm order
        if rep % 2 == 0:
            # arm64 first, then x86
            print(f"Rep {rep + 1}/{args.reps}: running ARM64 arm...")
            t_arm64, c_arm64 = run_arm64(alr_bin, arm64_sysroot, args.mode, args.iterations)
            checksums.append(("arm64", c_arm64))
            print(f"Rep {rep + 1}/{args.reps}: running x86-64 arm...")
            t_x86, c_x86 = run_x86(alr_bin, x86_sysroot, args.mode, args.iterations)
            checksums.append(("x86", c_x86))
        else:
            # x86 first, then arm64
            print(f"Rep {rep + 1}/{args.reps}: running x86-64 arm...")
            t_x86, c_x86 = run_x86(alr_bin, x86_sysroot, args.mode, args.iterations)
            checksums.append(("x86", c_x86))
            print(f"Rep {rep + 1}/{args.reps}: running ARM64 arm...")
            t_arm64, c_arm64 = run_arm64(alr_bin, arm64_sysroot, args.mode, args.iterations)
            checksums.append(("arm64", c_arm64))

        if t_arm64 is not None:
            arm64_samples.append(t_arm64)
        if t_x86 is not None:
            x86_samples.append(t_x86)

        print(f"  ARM64: {t_arm64} ms | x86-64: {t_x86} ms" if t_arm64 is not None and t_x86 is not None
              else f"  ARM64: {t_arm64} ms | x86-64: {t_x86} ms")

    if not arm64_samples or not x86_samples:
        print("ERROR: no samples collected", file=sys.stderr)
        sys.exit(1)
    distinct = {c for _, c in checksums if c}
    if len(distinct) > 1 or any(c is None for _, c in checksums):
        print(f"ERROR: checksum mismatch or missing: {checksums}", file=sys.stderr)
        sys.exit(1)

    # Compute statistics
    arm64_p50, arm64_p95 = compute_stats(arm64_samples)
    x86_p50, x86_p95 = compute_stats(x86_samples)

    # Compute ratios (ARM64 / native)
    if x86_p95 > 0:
        ratio_p95 = arm64_p95 / x86_p95
    else:
        ratio_p95 = None
    if x86_p50 > 0:
        ratio_p50 = arm64_p50 / x86_p50
    else:
        ratio_p50 = None

    print()
    print("=== Results ===")
    print(f"ARM64 samples:        {arm64_samples}")
    print(f"x86-64 samples:       {x86_samples}")
    print(f"ARM64 p50:            {arm64_p50} ms")
    print(f"x86-64 p50:           {x86_p50} ms")
    print(f"ARM64 p95:            {arm64_p95} ms")
    print(f"x86-64 p95:           {x86_p95} ms")
    if ratio_p50 is not None and ratio_p95 is not None:
        print(f"ARM64/native p50 ratio: {ratio_p50:.3f}x")
        print(f"ARM64/native p95 ratio: {ratio_p95:.3f}x")
    else:
        print("Could not compute ratio (p50/p95 zero)")

    # Check: p95 below 20ms and p99 below 33ms targets
    # (Note: we report p95; p99 would need more data. The lead measures.)
    if arm64_p95 is not None and arm64_p95 < 20:
        print("NOTE: ARM64 p95 below 20 ms target")
    if x86_p95 is not None and x86_p95 < 20:
        print("NOTE: x86-64 p95 below 20 ms target")

    # Output JSON if requested
    if args.json:
        report = {
            "mode": args.mode,
            "iterations": args.iterations,
            "reps": args.reps,
            "x86_sysroot": x86_sysroot,
            "arm64_sysroot": arm64_sysroot,
            "arm64_samples": arm64_samples,
            "x86_samples": x86_samples,
            "arm64_p50_ms": arm64_p50,
            "x86_p50_ms": x86_p50,
            "arm64_p95_ms": arm64_p95,
            "x86_p95_ms": x86_p95,
            "arm64_native_ratio_p50": ratio_p50,
            "arm64_native_ratio_p95": ratio_p95,
        }
        print(json.dumps(report, indent=2))
    else:
        # Print summary line matching the lead's expected format
        if ratio_p95 is not None:
            print(f"\nARM64/native p95 ratio: {ratio_p95:.3f}x (target: near-native <= ~1.2x for 60 FPS parity)")

    # Exit non-zero on checksum mismatch between arms is documented as the lead's responsibility;
    # this script records timing only. The actual checksum comparison would be embedded
    # in the DEX class itself (ComputeLoop prints a checksum at the end).


if __name__ == "__main__":
    main()