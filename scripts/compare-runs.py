#!/usr/bin/env python3
"""Compare paired ALR baseline/candidate frame-trace directories.

Each run directory must contain both still.trace and motion.trace.  Every trace
is a flat stream of big-endian uint64 nanosecond frame timestamps (8 bytes per
record).  Trailing partial records, empty traces, non-increasing timestamps and
missing files are rejected as corrupt/incomplete.

Usage:
    compare-runs.py --pair BASE_DIR CAND_DIR [--pair BASE_DIR CAND_DIR ...]
    compare-runs.py BASE_DIR:CAND_DIR [BASE_DIR:CAND_DIR ...]

Phases (still, motion) are summarized and paired separately.  Per phase the
script reports median paired gains, median/p95/p99 frame intervals and the
variability of the paired gains.  Trials shorter than --short-threshold-seconds
are labelled exploratory.  No candidate is promoted automatically.

Use --test to run the built-in stdlib test suite.
"""

import argparse
import json
import math
import os
import struct
import sys
import tempfile
import unittest
from typing import Dict, List, Optional, Sequence, Tuple

NS_PER_SECOND = 1_000_000_000
PHASES = ("still", "motion")
SCHEMA = "alr-compare-runs-v1"


class TraceError(Exception):
    """Raised when a trace cannot be read or is corrupt."""


def parse_timestamps(data: bytes) -> List[int]:
    """Parse big-endian uint64 nanosecond records; data length must be a multiple of 8."""
    if len(data) == 0:
        raise TraceError("corrupt empty trace")
    if len(data) % 8 != 0:
        raise TraceError(
            "corrupt trailing incomplete record (%d extra byte(s))" % (len(data) % 8)
        )
    return [record[0] for record in struct.iter_unpack(">Q", data)]


def read_trace(path: str, min_frames: int = 3) -> List[int]:
    """Read and validate one trace file."""
    try:
        with open(path, "rb") as handle:
            data = handle.read()
    except OSError as exc:
        raise TraceError("cannot read trace %s: %s" % (path, exc))
    timestamps = parse_timestamps(data)
    if len(timestamps) < min_frames:
        raise TraceError(
            "corrupt too few frames in %s (%d < %d)"
            % (path, len(timestamps), min_frames)
        )
    for index in range(1, len(timestamps)):
        if timestamps[index] <= timestamps[index - 1]:
            raise TraceError(
                "corrupt non-increasing timestamp in %s at record %d"
                % (path, index)
            )
    return timestamps


def percentile(values: Sequence[float], pct: float) -> Optional[float]:
    """Linear-interpolated percentile; values must already be sorted."""
    if not values:
        return None
    if len(values) == 1:
        return float(values[0])
    pct = max(0.0, min(100.0, float(pct)))
    position = (len(values) - 1) * pct / 100.0
    lo = int(position)
    hi = min(lo + 1, len(values) - 1)
    frac = position - lo
    return float(values[lo] + (values[hi] - values[lo]) * frac)


def median(values: Sequence[float]) -> Optional[float]:
    if not values:
        return None
    ordered = sorted(float(value) for value in values)
    return percentile(ordered, 50.0)


def variability(values: Sequence[float]) -> Dict[str, Optional[float]]:
    """Robust spread statistics for a series of paired gains."""
    count = len(values)
    if count == 0:
        return {
            "count": 0,
            "min": None,
            "max": None,
            "range": None,
            "median": None,
            "mad": None,
            "iqr": None,
            "stdev": None,
        }
    ordered = sorted(float(value) for value in values)
    med = percentile(ordered, 50.0)
    deviations = sorted(abs(value - med) for value in ordered)
    q25 = percentile(ordered, 25.0)
    q75 = percentile(ordered, 75.0)
    mean = sum(ordered) / count
    if count > 1:
        stdev = math.sqrt(
            sum((value - mean) ** 2 for value in ordered) / (count - 1)
        )
    else:
        stdev = 0.0
    return {
        "count": count,
        "min": ordered[0],
        "max": ordered[-1],
        "range": ordered[-1] - ordered[0],
        "median": med,
        "mad": percentile(deviations, 50.0),
        "iqr": q75 - q25,
        "stdev": stdev,
    }


def apply_warmup(
    timestamps: Sequence[int], warmup_ns: int = 0, warmup_frames: int = 0
) -> List[int]:
    kept = list(timestamps)
    start = kept[0] if kept else 0
    first_kept = 0
    if warmup_frames > 0:
        first_kept = min(len(kept), warmup_frames)
    if warmup_ns > 0:
        cutoff = start + warmup_ns
        while first_kept < len(kept) and kept[first_kept] < cutoff:
            first_kept += 1
    return kept[first_kept:]


def summarize_trace(
    timestamps: Sequence[int],
    warmup_ns: int = 0,
    warmup_frames: int = 0,
    short_threshold_s: float = 30.0,
) -> Dict[str, object]:
    kept = apply_warmup(timestamps, warmup_ns, warmup_frames)
    if len(kept) < 2:
        raise TraceError("too few frames after warmup")
    deltas = [later - earlier for earlier, later in zip(kept, kept[1:]) if later > earlier]
    if not deltas:
        raise TraceError("no positive frame intervals after warmup")
    interval_ms = sorted(delta / 1_000_000.0 for delta in deltas)
    duration_seconds = (kept[-1] - kept[0]) / NS_PER_SECOND
    fps = len(deltas) * NS_PER_SECOND / sum(deltas)
    exploratory = duration_seconds < short_threshold_s
    return {
        "samples_total": len(timestamps),
        "samples_used": len(kept),
        "duration_seconds": duration_seconds,
        "fps": fps,
        "frame_ms_median": percentile(interval_ms, 50.0),
        "frame_ms_p95": percentile(interval_ms, 95.0),
        "frame_ms_p99": percentile(interval_ms, 99.0),
        "frame_ms_max": interval_ms[-1],
        "exploratory": exploratory,
        "label": "exploratory" if exploratory else "full",
    }


def paired_gains(base: Dict[str, object], cand: Dict[str, object]) -> Dict[str, float]:
    base_median = float(base["frame_ms_median"])
    cand_median = float(cand["frame_ms_median"])
    base_p95 = float(base["frame_ms_p95"])
    cand_p95 = float(cand["frame_ms_p95"])
    base_p99 = float(base["frame_ms_p99"])
    cand_p99 = float(cand["frame_ms_p99"])
    base_fps = float(base["fps"])
    cand_fps = float(cand["fps"])
    return {
        "fps_gain_pct": (cand_fps - base_fps) / base_fps * 100.0,
        "median_interval_reduction_pct": (base_median - cand_median) / base_median * 100.0,
        "p95_reduction_pct": (base_p95 - cand_p95) / base_p95 * 100.0,
        "p99_reduction_pct": (base_p99 - cand_p99) / base_p99 * 100.0,
        "median_interval_delta_ms": cand_median - base_median,
    }


def aggregate_phase(
    phase: str,
    pair_results: Sequence[Dict[str, object]],
    short_threshold_s: float,
) -> Dict[str, object]:
    gain_keys = (
        "fps_gain_pct",
        "median_interval_reduction_pct",
        "p95_reduction_pct",
        "p99_reduction_pct",
    )
    gain_medians: Dict[str, Optional[float]] = {}
    gain_variability: Dict[str, Dict[str, Optional[float]]] = {}
    for key in gain_keys:
        series = [float(item["paired"][key]) for item in pair_results]
        gain_medians[key] = median(series)
        gain_variability[key] = variability(series)

    def side_stat(field: str, side: str) -> Optional[float]:
        return median([float(item[side][field]) for item in pair_results])

    baseline = {
        "fps_median": side_stat("fps", "baseline"),
        "median_interval_ms_median": side_stat("frame_ms_median", "baseline"),
        "p95_ms_median": side_stat("frame_ms_p95", "baseline"),
        "p99_ms_median": side_stat("frame_ms_p99", "baseline"),
    }
    candidate = {
        "fps_median": side_stat("fps", "candidate"),
        "median_interval_ms_median": side_stat("frame_ms_median", "candidate"),
        "p95_ms_median": side_stat("frame_ms_p95", "candidate"),
        "p99_ms_median": side_stat("frame_ms_p99", "candidate"),
    }
    exploratory = any(bool(item["exploratory"]) for item in pair_results)
    return {
        "phase": phase,
        "pair_count": len(pair_results),
        "exploratory": exploratory,
        "label": "exploratory" if exploratory else "full",
        "short_trial_threshold_seconds": short_threshold_s,
        "median_paired_gain_pct": gain_medians["median_interval_reduction_pct"],
        "median_paired_fps_gain_pct": gain_medians["fps_gain_pct"],
        "paired_gains_median_pct": gain_medians,
        "paired_gains_variability": gain_variability,
        "p95": {
            "baseline_ms_median": baseline["p95_ms_median"],
            "candidate_ms_median": candidate["p95_ms_median"],
            "paired_reduction_pct_median": gain_medians["p95_reduction_pct"],
        },
        "p99": {
            "baseline_ms_median": baseline["p99_ms_median"],
            "candidate_ms_median": candidate["p99_ms_median"],
            "paired_reduction_pct_median": gain_medians["p99_reduction_pct"],
        },
        "median_interval": {
            "baseline_ms_median": baseline["median_interval_ms_median"],
            "candidate_ms_median": candidate["median_interval_ms_median"],
            "paired_reduction_pct_median": gain_medians["median_interval_reduction_pct"],
        },
        "fps": {
            "baseline_median": baseline["fps_median"],
            "candidate_median": candidate["fps_median"],
            "paired_gain_pct_median": gain_medians["fps_gain_pct"],
        },
        "pairs": list(pair_results),
    }


def load_pair(
    base_dir: str,
    cand_dir: str,
    pair_number: int,
    min_frames: int,
    warmup_ns: int,
    warmup_frames: int,
    short_threshold_s: float,
) -> Tuple[Optional[Dict[str, Dict[str, object]]], List[str]]:
    errors: List[str] = []
    phase_results: Dict[str, Dict[str, object]] = {}
    side_dirs = {"baseline": base_dir, "candidate": cand_dir}
    for side, directory in side_dirs.items():
        if not os.path.exists(directory):
            errors.append(
                "pair %d %s directory missing: %s" % (pair_number, side, directory)
            )
        elif not os.path.isdir(directory):
            errors.append(
                "pair %d %s path is not a directory: %s"
                % (pair_number, side, directory)
            )
    if errors:
        return None, errors

    for phase in PHASES:
        loaded: Dict[str, List[int]] = {}
        for side, directory in side_dirs.items():
            path = os.path.join(directory, phase + ".trace")
            if not os.path.exists(path):
                errors.append(
                    "pair %d %s %s missing: %s"
                    % (pair_number, side, phase + ".trace", path)
                )
                continue
            if not os.path.isfile(path):
                errors.append(
                    "pair %d %s %s is not a file: %s"
                    % (pair_number, side, phase + ".trace", path)
                )
                continue
            try:
                loaded[side] = read_trace(path, min_frames=min_frames)
            except TraceError as exc:
                errors.append(
                    "pair %d %s %s: %s" % (pair_number, side, phase, exc)
                )
        if errors:
            return None, errors
        try:
            base_summary = summarize_trace(
                loaded["baseline"], warmup_ns, warmup_frames, short_threshold_s
            )
            cand_summary = summarize_trace(
                loaded["candidate"], warmup_ns, warmup_frames, short_threshold_s
            )
        except TraceError as exc:
            errors.append(
                "pair %d %s after warmup: %s" % (pair_number, phase, exc)
            )
            continue
        pair_phase = {
            "pair": pair_number,
            "phase": phase,
            "baseline_dir": base_dir,
            "candidate_dir": cand_dir,
            "baseline": base_summary,
            "candidate": cand_summary,
            "duration_delta_seconds": (
                float(cand_summary["duration_seconds"])
                - float(base_summary["duration_seconds"])
            ),
            "exploratory": bool(
                base_summary["exploratory"] or cand_summary["exploratory"]
            ),
            "paired": paired_gains(base_summary, cand_summary),
        }
        phase_results[phase] = pair_phase
    if errors:
        return None, errors
    return phase_results, errors


def compare_pairs(
    pairs: Sequence[Tuple[str, str]],
    min_frames: int = 3,
    warmup_ns: int = 0,
    warmup_frames: int = 0,
    short_threshold_s: float = 30.0,
) -> Tuple[Optional[Dict[str, object]], List[str]]:
    errors: List[str] = []
    by_phase: Dict[str, List[Dict[str, object]]] = {phase: [] for phase in PHASES}
    for index, (base_dir, cand_dir) in enumerate(pairs):
        result, pair_errors = load_pair(
            base_dir,
            cand_dir,
            index + 1,
            min_frames,
            warmup_ns,
            warmup_frames,
            short_threshold_s,
        )
        if pair_errors:
            errors.extend(pair_errors)
            continue
        assert result is not None
        for phase in PHASES:
            by_phase[phase].append(result[phase])
    if errors:
        return None, errors

    phases = {
        phase: aggregate_phase(phase, by_phase[phase], short_threshold_s)
        for phase in PHASES
    }
    exploratory = any(bool(phases[phase]["exploratory"]) for phase in PHASES)
    output = {
        "schema": SCHEMA,
        "exploratory": exploratory,
        "label": "exploratory" if exploratory else "full",
        "short_trial_threshold_seconds": short_threshold_s,
        "warmup_ns": warmup_ns,
        "warmup_frames": warmup_frames,
        "gain_definitions": {
            "median_paired_gain_pct": "median percent reduction in median frame interval vs baseline",
            "median_paired_fps_gain_pct": "median percent change in mean trace FPS vs baseline",
            "p95_reduction_pct": "percent reduction in p95 frame interval vs baseline",
            "p99_reduction_pct": "percent reduction in p99 frame interval vs baseline",
            "variability": "spread of per-pair gains across pairs (min/max/mad/iqr/stdev)",
        },
        "phases": phases,
        "promotion": {
            "automatic": False,
            "candidate_promoted": None,
            "note": "Candidates are never promoted automatically; the lead decides.",
        },
    }
    return output, errors


def collect_pairs(args: argparse.Namespace) -> List[Tuple[str, str]]:
    pairs: List[Tuple[str, str]] = []
    for base_dir, cand_dir in args.pair or []:
        pairs.append((base_dir, cand_dir))
    for token in args.positional_pairs or []:
        if ":" not in token:
            raise ValueError(
                "positional pair %r must have the form BASE_DIR:CAND_DIR" % token
            )
        base_dir, cand_dir = token.split(":", 1)
        if not base_dir or not cand_dir:
            raise ValueError(
                "positional pair %r must have the form BASE_DIR:CAND_DIR" % token
            )
        pairs.append((base_dir, cand_dir))
    return pairs


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description=(
            "Compare paired baseline/candidate directories containing "
            "still.trace and motion.trace (big-endian u64 ns)."
        )
    )
    parser.add_argument(
        "--pair",
        nargs=2,
        action="append",
        metavar=("BASELINE_DIR", "CANDIDATE_DIR"),
        default=[],
        help="paired run directories; repeat for multiple pairs",
    )
    parser.add_argument(
        "positional_pairs",
        nargs="*",
        metavar="BASE:CAND",
        help="additional pairs in BASE_DIR:CAND_DIR form",
    )
    parser.add_argument(
        "--min-frames",
        type=int,
        default=3,
        help="minimum raw frame records per trace before rejecting (default: 3)",
    )
    parser.add_argument(
        "--warmup-ms",
        type=float,
        default=0.0,
        help="discard frames in this initial time window (mutually exclusive with --warmup-frames)",
    )
    parser.add_argument(
        "--warmup-frames",
        type=int,
        default=0,
        help="discard this many initial frames (mutually exclusive with --warmup-ms)",
    )
    parser.add_argument(
        "--short-threshold-seconds",
        type=float,
        default=30.0,
        help="trials shorter than this are labelled exploratory (default: 30)",
    )
    parser.add_argument("--indent", type=int, default=2)
    parser.add_argument("--test", action="store_true", help="run built-in tests")
    return parser


def main(argv: Optional[Sequence[str]] = None) -> int:
    args = build_parser().parse_args(argv)
    if args.test:
        suite = unittest.main(module=__name__, argv=[sys.argv[0]], exit=False)
        return int(not suite.result.wasSuccessful())

    if args.min_frames < 2:
        print("error: --min-frames must be at least 2", file=sys.stderr)
        return 2
    if (
        not math.isfinite(args.warmup_ms)
        or not math.isfinite(args.short_threshold_seconds)
        or min(args.warmup_ms, args.short_threshold_seconds) < 0
        or args.warmup_frames < 0
    ):
        print("error: warmup and threshold must be finite and non-negative", file=sys.stderr)
        return 2
    if args.warmup_ms > 0 and args.warmup_frames > 0:
        print("error: use only one warmup option", file=sys.stderr)
        return 2
    warmup_ns = int(args.warmup_ms * 1_000_000) if args.warmup_ms > 0 else 0

    try:
        pairs = collect_pairs(args)
    except ValueError as exc:
        print("error: %s" % exc, file=sys.stderr)
        return 2
    if not pairs:
        print("error: at least one baseline/candidate pair is required", file=sys.stderr)
        return 2

    result, errors = compare_pairs(
        pairs,
        min_frames=args.min_frames,
        warmup_ns=warmup_ns,
        warmup_frames=args.warmup_frames,
        short_threshold_s=args.short_threshold_seconds,
    )
    if errors or result is None:
        for message in errors:
            print("error: %s" % message, file=sys.stderr)
        return 2
    json.dump(result, sys.stdout, indent=args.indent, sort_keys=True)
    sys.stdout.write("\n")
    return 0


class CompareRunsTests(unittest.TestCase):
    def pack(self, values: Sequence[int]) -> bytes:
        return b"".join(struct.pack(">Q", int(value)) for value in values)

    def stamps_ms(self, durations_ms: Sequence[float], start_ms: float = 1000.0) -> List[int]:
        stamps = [int(round(start_ms * 1_000_000))]
        for duration in durations_ms:
            stamps.append(stamps[-1] + int(round(duration * 1_000_000)))
        return stamps

    def write_trace(self, directory: str, phase: str, durations_ms: Sequence[float]) -> None:
        os.makedirs(directory, exist_ok=True)
        path = os.path.join(directory, phase + ".trace")
        with open(path, "wb") as handle:
            handle.write(self.pack(self.stamps_ms(durations_ms)))

    def write_run(self, directory: str, still: Sequence[float], motion: Sequence[float]) -> None:
        self.write_trace(directory, "still", still)
        self.write_trace(directory, "motion", motion)

    def invoke(self, argv: Sequence[str]) -> Tuple[int, str, str]:
        import io
        from contextlib import redirect_stderr, redirect_stdout

        out = io.StringIO()
        err = io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            rc = main(list(argv))
        return rc, out.getvalue(), err.getvalue()

    def test_parse_rejects_corrupt(self):
        self.assertEqual(parse_timestamps(struct.pack(">Q", 42)), [42])
        with self.assertRaises(TraceError):
            parse_timestamps(b"")
        with self.assertRaises(TraceError):
            parse_timestamps(b"\x00" * 9)

    def test_paired_gains_percentiles_and_phase_separation(self):
        with tempfile.TemporaryDirectory() as root:
            pairs = []
            # Still gains: 20%, 20%, 10% median interval reductions.
            specs = [
                (20.0, 16.0),
                (25.0, 20.0),
                (20.0, 18.0),
            ]
            for index, (base_ms, cand_ms) in enumerate(specs):
                base_dir = os.path.join(root, "base%d" % index)
                cand_dir = os.path.join(root, "cand%d" % index)
                # 80 deltas: >1 s trials so all are full-length for a 1 s threshold.
                self.write_run(base_dir, [base_ms] * 80, [40.0] * 80)
                self.write_run(cand_dir, [cand_ms] * 80, [20.0] * 80)
                pairs.extend(["--pair", base_dir, cand_dir])
            rc, out, err = self.invoke(
                pairs + ["--short-threshold-seconds", "1.0"]
            )
            self.assertEqual(rc, 0, err)
            result = json.loads(out)

            still = result["phases"]["still"]
            motion = result["phases"]["motion"]
            self.assertEqual(still["pair_count"], 3)
            self.assertAlmostEqual(still["median_paired_gain_pct"], 20.0, places=6)
            self.assertAlmostEqual(still["median_paired_fps_gain_pct"], 25.0, places=6)
            self.assertAlmostEqual(motion["median_paired_gain_pct"], 50.0, places=6)
            self.assertAlmostEqual(motion["median_paired_fps_gain_pct"], 100.0, places=6)
            self.assertFalse(still["exploratory"])
            self.assertEqual(still["label"], "full")
            self.assertAlmostEqual(still["p95"]["baseline_ms_median"], 20.0, places=6)
            self.assertAlmostEqual(still["p95"]["candidate_ms_median"], 18.0, places=6)
            self.assertAlmostEqual(still["p99"]["baseline_ms_median"], 20.0, places=6)
            still_var = still["paired_gains_variability"]["median_interval_reduction_pct"]
            self.assertAlmostEqual(still_var["min"], 10.0, places=6)
            self.assertAlmostEqual(still_var["max"], 20.0, places=6)
            self.assertAlmostEqual(still_var["median"], 20.0, places=6)
            self.assertFalse(result["promotion"]["automatic"])
            self.assertIsNone(result["promotion"]["candidate_promoted"])

    def test_p95_p99_exact_and_short_trial_exploratory(self):
        with tempfile.TemporaryDirectory() as root:
            base_dir = os.path.join(root, "base")
            cand_dir = os.path.join(root, "cand")
            base_still = [10.0, 10.0, 10.0, 20.0]
            cand_still = [10.0, 10.0, 10.0, 10.0]
            self.write_run(base_dir, base_still, [10.0] * 40)
            self.write_run(cand_dir, cand_still, [10.0, 10.0, 10.0, 20.0])
            rc, out, err = self.invoke(
                ["--pair", base_dir, cand_dir, "--min-frames", "3"]
            )
            self.assertEqual(rc, 0, err)
            result = json.loads(out)
            still = result["phases"]["still"]
            motion = result["phases"]["motion"]
            self.assertTrue(still["exploratory"])
            self.assertEqual(still["label"], "exploratory")
            self.assertTrue(result["exploratory"])
            self.assertAlmostEqual(still["p95"]["baseline_ms_median"], 18.5, places=6)
            self.assertAlmostEqual(still["p95"]["candidate_ms_median"], 10.0, places=6)
            self.assertAlmostEqual(still["p99"]["baseline_ms_median"], 19.7, places=6)
            self.assertAlmostEqual(
                still["paired_gains_median_pct"]["p95_reduction_pct"],
                45.94594594594595,
                places=6,
            )
            self.assertAlmostEqual(
                still["paired_gains_median_pct"]["p99_reduction_pct"],
                49.238578680203046,
                places=6,
            )
            self.assertAlmostEqual(motion["median_paired_gain_pct"], 0.0, places=6)

    def test_rejects_missing_pairs_and_corrupt_traces(self):
        with tempfile.TemporaryDirectory() as root:
            base_dir = os.path.join(root, "base")
            cand_dir = os.path.join(root, "cand")
            self.write_run(base_dir, [10.0] * 8, [10.0] * 8)
            self.write_run(cand_dir, [10.0] * 8, [10.0] * 8)

            # Missing candidate directory.
            rc, out, err = self.invoke(["--pair", base_dir, os.path.join(root, "nope")])
            self.assertEqual(rc, 2)
            self.assertEqual(out, "")
            self.assertIn("missing", err)

            # Missing trace file.
            os.remove(os.path.join(cand_dir, "motion.trace"))
            rc, out, err = self.invoke(["--pair", base_dir, cand_dir])
            self.assertEqual(rc, 2)
            self.assertIn("motion.trace", err)
            self.write_trace(cand_dir, "motion", [10.0] * 8)

            # Trailing partial record.
            with open(os.path.join(cand_dir, "still.trace"), "ab") as handle:
                handle.write(b"\x00\x01\x02")
            rc, out, err = self.invoke(["--pair", base_dir, cand_dir])
            self.assertEqual(rc, 2)
            self.assertIn("corrupt", err)
            self.write_trace(cand_dir, "still", [10.0] * 8)

            # Empty file.
            with open(os.path.join(base_dir, "still.trace"), "wb"):
                pass
            rc, out, err = self.invoke(["--pair", base_dir, cand_dir])
            self.assertEqual(rc, 2)
            self.assertIn("corrupt", err)
            self.write_trace(base_dir, "still", [10.0] * 8)

            # Non-increasing timestamps.
            with open(os.path.join(base_dir, "still.trace"), "wb") as handle:
                handle.write(self.pack([0, 10_000_000, 5_000_000, 20_000_000]))
            rc, out, err = self.invoke(["--pair", base_dir, cand_dir])
            self.assertEqual(rc, 2)
            self.assertIn("non-increasing", err)
            self.write_trace(base_dir, "still", [10.0] * 8)

            # Too few frames for minimum.
            self.write_trace(base_dir, "still", [10.0])
            rc, out, err = self.invoke(
                ["--pair", base_dir, cand_dir, "--min-frames", "5"]
            )
            self.assertEqual(rc, 2)
            self.assertIn("too few frames", err)

    def test_warmup_and_positional_pairs(self):
        with tempfile.TemporaryDirectory() as root:
            base_dir = os.path.join(root, "base")
            cand_dir = os.path.join(root, "cand")
            self.write_run(base_dir, [100.0, 10.0, 10.0, 10.0], [10.0] * 10)
            self.write_run(cand_dir, [10.0, 20.0, 20.0, 20.0], [10.0] * 10)
            rc, out, err = self.invoke(
                [base_dir + ":" + cand_dir, "--warmup-frames", "1"]
            )
            self.assertEqual(rc, 0, err)
            result = json.loads(out)
            still = result["phases"]["still"]
            self.assertEqual(still["pairs"][0]["baseline"]["samples_used"], 4)
            self.assertEqual(still["pairs"][0]["candidate"]["samples_used"], 4)
            # After dropping 1 frame: base 10 ms, candidate 20 ms -> -100% reduction.
            self.assertAlmostEqual(still["median_paired_gain_pct"], -100.0, places=6)

            rc, out, err = self.invoke(
                ["--pair", base_dir, cand_dir, "--warmup-ms", "10", "--warmup-frames", "1"]
            )
            self.assertEqual(rc, 2)
            self.assertIn("only one warmup", err)


if __name__ == "__main__":
    raise SystemExit(main())
