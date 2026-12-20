#!/usr/bin/env python3
"""Compare the existing dbtbench fixture across QEMU CPU models.

The fixture (out/classes.dex, ComputeLoop) is run unchanged through `alr art`
on the ARM64 sysroot. Each run gets exactly one explicit QEMU `-cpu` model via
ALR_QEMU_ARGS, and model order is rotated deterministically per repetition so
ordering drift does not favour one model.

Defaults compare max, cortex-a72 and cortex-a76. Results are printed to stdout
(optionally JSON); the script does not write any files.
"""

import argparse
import hashlib
import json
import math
import os
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_DEX = os.path.join(HERE, "out", "classes.dex")

MODEL_MAP = {
    "max": ("max", "max"),
    "a72": ("a72", "cortex-a72"),
    "cortex-a72": ("a72", "cortex-a72"),
    "a76": ("a76", "cortex-a76"),
    "cortex-a76": ("a76", "cortex-a76"),
}
DEFAULT_MODELS = "max,a72,a76"


def default_arm64():
    return os.environ.get(
        "ALR_ANDROID_SYSROOT_ARM64",
        os.path.join(os.environ.get("HOME", ""), ".cache/alr/android16-arm64/sysroot"),
    )


def normalize_models(spec):
    """Return ordered (name, qemu_cpu) pairs with duplicates removed."""
    models = []
    seen = set()
    for raw in spec.split(","):
        raw = raw.strip()
        if not raw:
            continue
        entry = MODEL_MAP.get(raw.lower())
        if entry is None:
            choices = ", ".join(sorted(MODEL_MAP))
            raise ValueError(f"unknown CPU model {raw!r} (choose from: {choices})")
        name, cpu = entry
        if name not in seen:
            seen.add(name)
            models.append((name, cpu))
    if not models:
        raise ValueError("at least one CPU model is required")
    return models


def qemu_env(base_env, cpu):
    """Copy the environment and set a single explicit QEMU -cpu model."""
    env = dict(base_env)
    tokens = env.get("ALR_QEMU_ARGS", "").split()
    out = []
    i = 0
    while i < len(tokens):
        token = tokens[i]
        if token == "-cpu":
            i += 2
            continue
        if token.startswith("-cpu="):
            i += 1
            continue
        out.append(token)
        i += 1
    out.extend(["-cpu", cpu])
    env["ALR_QEMU_ARGS"] = " ".join(out)
    return env


def percentile(samples, fraction):
    """Linear-interpolated percentile using a fraction in [0, 1]."""
    ordered = sorted(samples)
    if not ordered:
        return None
    if len(ordered) == 1:
        return float(ordered[0])
    pos = (len(ordered) - 1) * fraction
    low = int(math.floor(pos))
    high = int(math.ceil(pos))
    if low == high:
        return float(ordered[low])
    weight = pos - low
    return float(ordered[low]) * (1.0 - weight) + float(ordered[high]) * weight


def summarize(samples):
    return {
        "samples_ms": list(samples),
        "p50_ms": percentile(samples, 0.50),
        "p95_ms": percentile(samples, 0.95),
        "min_ms": min(samples) if samples else None,
        "max_ms": max(samples) if samples else None,
    }


def rotate(order, rep):
    if not order:
        return []
    offset = rep % len(order)
    return order[offset:] + order[:offset]


def fixture_sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def run_one(alr_bin, sysroot, dex, mode, iterations, cpu):
    env = qemu_env(os.environ, cpu)
    cmd = [
        alr_bin,
        "art",
        "--sysroot",
        sysroot,
        dex,
        "ComputeLoop",
        mode,
        str(iterations),
    ]
    try:
        result = subprocess.run(cmd, capture_output=True, text=True, env=env)
    except OSError as exc:
        raise RuntimeError(f"could not run {alr_bin!r}: {exc}") from exc
    if result.returncode != 0:
        detail = (result.stderr or result.stdout or "").strip()
        raise RuntimeError(
            f"alr art failed for cpu={cpu} (exit {result.returncode}): {detail[-2000:]}"
        )
    timing = re.search(r"finished ok in (\d+) ms", result.stderr)
    if timing is None:
        raise RuntimeError(
            f"no elapsed time in stderr for cpu={cpu}: {result.stderr.strip()[-2000:]}"
        )
    checksum_match = re.search(r"checksum=([0-9a-fA-F]+)", result.stdout)
    checksum = checksum_match.group(1).lower() if checksum_match else None
    return int(timing.group(1)), checksum


def build_report(models, mode, iterations, reps, dex, dex_hash, schedule, samples, checksums, sysroot, alr_bin):
    model_reports = {}
    for name, cpu in models:
        entry = {
            "qemu_cpu": cpu,
            "checksums": list(checksums[name]),
        }
        entry.update(summarize(samples[name]))
        model_reports[name] = entry

    reference = models[0][0]
    ref = model_reports[reference]
    for name, _ in models:
        entry = model_reports[name]
        for field in ("p50_ms", "p95_ms"):
            if ref[field] and entry[field] is not None:
                entry[f"{field[:-3]}_ratio_vs_{reference}"] = entry[field] / ref[field]

    all_checksums = [c for name, _ in models for c in checksums[name]]
    present = all(c is not None for c in all_checksums)
    unique = sorted({c for c in all_checksums if c is not None})
    checksum_ok = present and len(unique) == 1

    return {
        "fixture": dex,
        "fixture_sha256": dex_hash,
        "arm64_sysroot": sysroot,
        "alr": alr_bin,
        "mode": mode,
        "iterations": iterations,
        "reps": reps,
        "models_requested": [name for name, _ in models],
        "reference_model": reference,
        "schedule_order": schedule,
        "models": model_reports,
        "checksum": unique[0] if checksum_ok else None,
        "checksum_ok": checksum_ok,
    }


def print_plain(report):
    print(
        "CPU model comparison: mode={mode} iterations={iterations} reps={reps}".format(
            **report
        )
    )
    print(f"fixture: {report['fixture']} (sha256 {report['fixture_sha256']})")
    print(f"arm64 sysroot: {report['arm64_sysroot']}")
    print()
    print(f"{'model':<6} {'qemu_cpu':<12} {'p50_ms':>10} {'p95_ms':>10}  samples_ms")
    for name in report["models_requested"]:
        entry = report["models"][name]
        print(
            f"{name:<6} {entry['qemu_cpu']:<12} "
            f"{entry['p50_ms']:>10.2f} {entry['p95_ms']:>10.2f}  {entry['samples_ms']}"
        )
    print()
    if report["checksum_ok"]:
        print(f"checksum: {report['checksum']} (matched all models)")
    else:
        print("checksum: MISMATCH or missing")
        for name in report["models_requested"]:
            entry = report["models"][name]
            print(f"  {name}: {entry['checksums']}")


def run_selftest(as_json):
    models = normalize_models(DEFAULT_MODELS)
    samples = {
        "max": [120, 118, 119],
        "a72": [100, 101, 99],
        "a76": [105, 104, 106],
    }
    checksums = {name: ["abc123", "abc123", "abc123"] for name, _ in models}
    schedule = [rotate([name for name, _ in models], rep) for rep in range(3)]
    report = build_report(
        models,
        "int",
        1000,
        3,
        DEFAULT_DEX,
        "synthetic",
        schedule,
        samples,
        checksums,
        default_arm64(),
        "alr",
    )
    expected_rotation = [
        ["max", "a72", "a76"],
        ["a72", "a76", "max"],
        ["a76", "max", "a72"],
    ]
    assert schedule == expected_rotation, schedule
    assert abs(percentile([1, 2], 0.5) - 1.5) < 1e-9
    assert percentile([5], 0.95) == 5.0
    assert qemu_env({"ALR_QEMU_ARGS": "-foo bar -cpu old"}, "max")[
        "ALR_QEMU_ARGS"
    ] == "-foo bar -cpu max"
    assert report["checksum_ok"]
    assert report["models"]["a72"]["p50_ms"] < report["models"]["max"]["p50_ms"]
    if as_json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print("selftest ok")
    return 0


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        description="Compare dbtbench ComputeLoop timings across QEMU CPU models"
    )
    parser.add_argument("--alr", default="alr", help="Path to the alr binary (default: on PATH)")
    parser.add_argument(
        "--arm64",
        default=None,
        help="ARM64 sysroot (default: $ALR_ANDROID_SYSROOT_ARM64 or ~/.cache/alr/android16-arm64/sysroot)",
    )
    parser.add_argument("--dex", default=DEFAULT_DEX, help="Existing dbtbench fixture DEX")
    parser.add_argument("--mode", choices=["int", "float"], default="int", help="ComputeLoop mode")
    parser.add_argument(
        "--iterations",
        type=int,
        default=5_000_000,
        help="ComputeLoop iterations per run (default: 5000000)",
    )
    parser.add_argument(
        "--reps",
        type=int,
        default=3,
        help="Repetitions per model; order rotates each repetition (default: 3)",
    )
    parser.add_argument(
        "--models",
        default=DEFAULT_MODELS,
        help="Comma-separated models: max, a72, a76 (default: max,a72,a76)",
    )
    parser.add_argument("--json", action="store_true", help="Emit JSON results")
    parser.add_argument("--test", action="store_true", help="Run deterministic self-test only")
    return parser.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    if args.test:
        try:
            return run_selftest(args.json)
        except (ValueError, AssertionError) as exc:
            print(f"ERROR: selftest failed: {exc}", file=sys.stderr)
            return 1

    try:
        models = normalize_models(args.models)
    except ValueError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1
    if args.iterations <= 0:
        print("ERROR: --iterations must be positive", file=sys.stderr)
        return 1
    if args.reps <= 0:
        print("ERROR: --reps must be positive", file=sys.stderr)
        return 1

    alr_bin = args.alr
    if shutil.which(alr_bin) is None and not (os.path.isfile(alr_bin) and os.access(alr_bin, os.X_OK)):
        print(f"ERROR: alr binary {alr_bin!r} not found or not executable", file=sys.stderr)
        return 1
    dex = os.path.abspath(args.dex)
    if not os.path.isfile(dex):
        print(f"ERROR: missing fixture DEX {dex}; run build-fixtures.sh first", file=sys.stderr)
        return 1
    sysroot = os.path.abspath(args.arm64 if args.arm64 else default_arm64())
    dex_hash = fixture_sha256(dex)

    names = [name for name, _ in models]
    samples = {name: [] for name in names}
    checksums = {name: [] for name in names}
    schedule = []

    try:
        for rep in range(args.reps):
            order = rotate(names, rep)
            schedule.append(order)
            for name in order:
                cpu = dict(models)[name]
                elapsed, checksum = run_one(
                    alr_bin, sysroot, dex, args.mode, args.iterations, cpu
                )
                samples[name].append(elapsed)
                checksums[name].append(checksum)
    except RuntimeError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    if any(not samples[name] for name in names):
        print("ERROR: no samples collected", file=sys.stderr)
        return 1

    report = build_report(
        models,
        args.mode,
        args.iterations,
        args.reps,
        dex,
        dex_hash,
        schedule,
        samples,
        checksums,
        sysroot,
        alr_bin,
    )
    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print_plain(report)
    return 0 if report["checksum_ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
