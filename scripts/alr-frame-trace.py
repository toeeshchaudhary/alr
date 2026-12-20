#!/usr/bin/env python3
"""Summarize a binary trace of big-endian uint64 nanosecond frame timestamps.

Trace format: a flat stream of 8-byte big-endian unsigned 64-bit integers.
Each complete record is one frame timestamp in nanoseconds.  Any trailing
incomplete record (< 8 bytes) is ignored and reported.

FPS samples are derived from consecutive frame deltas:
    fps = 1e9 / delta_ns

Warmup options (mutually exclusive, applied from the first valid timestamp):
    --warmup-seconds SEC
    --warmup-ms MS
    --warmup-frames N
    --warmup-ns NS

Output is JSON on stdout.  Use --test to run the built-in test suite.
"""

import argparse
import json
import math
import struct
import sys
import unittest
from typing import Dict, List, Optional, Sequence, Tuple

NS_PER_SECOND = 1_000_000_000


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


def summarize(
    timestamps: Sequence[int],
    warmup_ns: int = 0,
    warmup_frames: int = 0,
    verbose: bool = False,
) -> Dict[str, object]:
    total = len(timestamps)
    if total == 0:
        result: Dict[str, object] = {
            "samples_total": 0,
            "samples_used": 0,
            "warmup_applied_ns": 0,
            "warmup_applied_frames": 0,
            "duration_ns": 0,
            "duration_seconds": 0.0,
            "fps": 0.0,
            "fps_median": None,
            "fps_p95": None,
            "fps_p99": None,
            "fps_min": None,
            "fps_max": None,
            "frame_ms_median": None,
            "frame_ms_p95": None,
            "frame_ms_p99": None,
            "trailing_incomplete_bytes": 0,
        }
        return result

    start = timestamps[0]
    first_kept = 0
    if warmup_frames > 0:
        first_kept = max(first_kept, min(total, warmup_frames))
    if warmup_ns > 0:
        cutoff = start + warmup_ns
        while first_kept < total and timestamps[first_kept] < cutoff:
            first_kept += 1

    kept = list(timestamps[first_kept:])
    deltas = [b - a for a, b in zip(kept, kept[1:]) if b > a]
    fps_values = sorted(NS_PER_SECOND / d for d in deltas)
    ms_values = sorted(d / 1_000_000.0 for d in deltas)

    total_duration_ns = max(0, kept[-1] - kept[0]) if len(kept) > 1 else 0
    result = {
        "samples_total": total,
        "samples_used": len(kept),
        "warmup_applied_ns": warmup_ns,
        "warmup_applied_frames": warmup_frames,
        "duration_ns": total_duration_ns,
        "duration_seconds": total_duration_ns / NS_PER_SECOND,
        "fps": len(deltas) * NS_PER_SECOND / sum(deltas)
        if deltas and sum(deltas) > 0
        else 0.0,
        "fps_median": percentile(fps_values, 50),
        "fps_p95": percentile(fps_values, 95),
        "fps_p99": percentile(fps_values, 99),
        "fps_min": fps_values[0] if fps_values else None,
        "fps_max": fps_values[-1] if fps_values else None,
        "frame_ms_median": percentile(ms_values, 50),
        "frame_ms_p95": percentile(ms_values, 95),
        "frame_ms_p99": percentile(ms_values, 99),
        "trailing_incomplete_bytes": 0,
    }
    if verbose:
        result["first_timestamp_ns"] = kept[0] if kept else None
        result["last_timestamp_ns"] = kept[-1] if kept else None
    return result


def summarize_bytes(data: bytes, **kwargs) -> Dict[str, object]:
    timestamps, trailing = parse_timestamps(data)
    verbose = bool(kwargs.pop("verbose", False))
    result = summarize(timestamps, verbose=verbose, **kwargs)
    result["trailing_incomplete_bytes"] = trailing
    return result


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Summarize big-endian u64 nanosecond frame timestamp trace."
    )
    parser.add_argument("path", nargs="?", help="trace file path (default: stdin)")
    parser.add_argument("--warmup-seconds", type=float, default=0.0)
    parser.add_argument("--warmup-ms", type=float, default=0.0)
    parser.add_argument("--warmup-ns", type=int, default=0)
    parser.add_argument("--warmup-frames", type=int, default=0)
    parser.add_argument("--verbose", action="store_true")
    parser.add_argument("--indent", type=int, default=None)
    parser.add_argument("--test", action="store_true", help="run built-in tests")
    return parser


def main(argv: Optional[Sequence[str]] = None) -> int:
    args = build_parser().parse_args(argv)
    if args.test:
        suite = unittest.main(module=__name__, argv=[sys.argv[0]], exit=False)
        return int(not suite.result.wasSuccessful())

    if (not math.isfinite(args.warmup_seconds) or not math.isfinite(args.warmup_ms)
            or min(args.warmup_seconds, args.warmup_ms, args.warmup_ns, args.warmup_frames) < 0):
        print("error: warmup must be finite and non-negative", file=sys.stderr)
        return 2
    warmup_sources = [
        args.warmup_seconds > 0,
        args.warmup_ms > 0,
        args.warmup_ns > 0,
        args.warmup_frames > 0,
    ]
    if sum(warmup_sources) > 1:
        print(
            "error: use only one warmup option",
            file=sys.stderr,
        )
        return 2

    warmup_ns = 0
    if args.warmup_seconds > 0:
        warmup_ns = int(args.warmup_seconds * NS_PER_SECOND)
    elif args.warmup_ms > 0:
        warmup_ns = int(args.warmup_ms * 1_000_000)
    elif args.warmup_ns > 0:
        warmup_ns = args.warmup_ns

    if args.path:
        with open(args.path, "rb") as fh:
            data = fh.read()
    else:
        data = sys.stdin.buffer.read()

    try:
        result = summarize_bytes(
            data,
            warmup_ns=warmup_ns,
            warmup_frames=max(0, args.warmup_frames),
            verbose=args.verbose,
        )
    except Exception as exc:  # pragma: no cover - defensive
        print("error: %s" % exc, file=sys.stderr)
        return 1

    json.dump(result, sys.stdout, indent=args.indent, sort_keys=True)
    sys.stdout.write("\n")
    return 0


class TraceTests(unittest.TestCase):
    def pack(self, values):
        return b"".join(struct.pack(">Q", v) for v in values)

    def test_parse_trailing_bytes(self):
        data = self.pack([10, 20]) + b"\x00\x01\x02"
        ts, trailing = parse_timestamps(data)
        self.assertEqual(ts, [10, 20])
        self.assertEqual(trailing, 3)

    def test_empty_trace(self):
        result = summarize_bytes(b"")
        self.assertEqual(result["samples_total"], 0)
        self.assertIsNone(result["fps_median"])
        self.assertEqual(result["fps"], 0.0)

    def test_regular_fps(self):
        step = 10_000_000  # 10 ms -> 100 fps
        data = self.pack([1000 + i * step for i in range(101)])
        result = summarize_bytes(data)
        self.assertEqual(result["samples_total"], 101)
        self.assertEqual(result["samples_used"], 101)
        self.assertAlmostEqual(result["fps"], 100.0, places=6)
        self.assertAlmostEqual(result["fps_median"], 100.0, places=6)
        self.assertAlmostEqual(result["fps_p95"], 100.0, places=6)
        self.assertAlmostEqual(result["fps_p99"], 100.0, places=6)
        self.assertAlmostEqual(result["frame_ms_median"], 10.0, places=6)

    def test_warmup_by_time(self):
        step = 10_000_000
        stamps = [1000 + i * step for i in range(20)]
        data = self.pack(stamps)
        result = summarize_bytes(data, warmup_ns=50_000_000)
        # cutoff = 1000 + 50ms; timestamps < cutoff skipped -> 15 kept
        self.assertEqual(result["samples_used"], 15)
        self.assertEqual(result["samples_total"], 20)

    def test_warmup_by_frames(self):
        data = self.pack([1000 + i * 5_000_000 for i in range(10)])
        result = summarize_bytes(data, warmup_frames=5)
        self.assertEqual(result["samples_used"], 5)

    def test_variable_fps_percentiles(self):
        # deltas: 10ms (100fps), 20ms (50fps), 5ms (200fps)
        stamps = [0, 10_000_000, 30_000_000, 35_000_000]
        result = summarize_bytes(self.pack(stamps))
        self.assertEqual(result["fps_min"], 50.0)
        self.assertEqual(result["fps_max"], 200.0)
        self.assertAlmostEqual(result["fps_median"], 100.0, places=6)
        self.assertAlmostEqual(result["fps_p95"], 190.0, places=6)
        self.assertAlmostEqual(result["fps_p99"], 198.0, places=6)

    def test_verbose_warmup_past_end(self):
        out = summarize([3, 9], warmup_frames=2, verbose=True)
        self.assertEqual(out["samples_used"], 0)
        self.assertIsNone(out["last_timestamp_ns"])
        self.assertIsNone(out["first_timestamp_ns"])

    def test_non_monotonic_skipped(self):
        data = self.pack([0, 10_000_000, 10_000_000, 20_000_000])
        result = summarize_bytes(data)
        self.assertEqual(result["samples_used"], 4)
        self.assertAlmostEqual(result["fps"], 100.0, places=6)

    def test_cli_reads_file_and_json(self):
        import io
        import tempfile
        from contextlib import redirect_stdout

        data = self.pack([0, 10_000_000, 20_000_000])
        with tempfile.NamedTemporaryFile(suffix=".bin", delete=True) as fh:
            fh.write(data)
            fh.flush()
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = main([fh.name, "--warmup-frames", "1"])
        self.assertEqual(rc, 0)
        parsed = json.loads(buf.getvalue())
        self.assertEqual(parsed["samples_used"], 2)
        self.assertAlmostEqual(parsed["fps"], 100.0, places=6)

    def test_cli_rejects_multiple_warmups(self):
        import io
        from contextlib import redirect_stderr

        err = io.StringIO()
        with redirect_stderr(err):
            rc = main(["missing.bin", "--warmup-ms", "10", "--warmup-frames", "2"])
        self.assertEqual(rc, 2)
        self.assertIn("only one warmup", err.getvalue())


if __name__ == "__main__":
    raise SystemExit(main())
