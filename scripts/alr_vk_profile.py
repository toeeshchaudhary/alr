#!/usr/bin/env python3
"""Offline analyzer and synthetic-test target for ALR_VK_PROFILE bridge logs.

Stdlib only. Parses the aggregated host profiler lines emitted by bridge.c:
  alr-vk: <ms> ms, <n> calls, <ms> ms in handlers, <n> token slots \
     <op>=<calls>/<ms>ms ... reads=<n> replies=<n> bytes=<n>
Older logs may omit reads/replies/bytes and/or token slots. Higher-level
failure, allocation and queue-submission lines are also summarized.

Run:  python3 alr_vk_profile.py LOG [LOG ...] [--json] [--top N]
"""

import argparse
import json
import math
import re
import sys

LIMIT = 262144
SUBMIT_STEP = 100

PROFILE_RE = re.compile(
    r"alr-vk:\s+(?P<elapsed>[0-9]+(?:\.[0-9]+)?)\s+ms,\s+"
    r"(?P<calls>\d+)\s+calls,\s+"
    r"(?P<handler>[0-9]+(?:\.[0-9]+)?)\s+ms in handlers"
    r"(?:,\s+(?P<tokens>\d+)\s+token slots)?"
)
OP_RE = re.compile(r"([A-Za-z_][A-Za-z0-9_]*)=(\d+)/([0-9]+(?:\.[0-9]+)?)ms")
READS_RE = re.compile(r"\breads=(\d+)\b")
REPLIES_RE = re.compile(r"\breplies=(\d+)\b")
BYTES_RE = re.compile(r"\bbytes=(\d+)\b")

ALLOC_RE = re.compile(r"alr-vk: alloc id=(\d+) type=(\d+) size=(\d+)")
SUBMIT_RE = re.compile(r"alr-vk: (\d+) queue submissions\s*$")
RESULT_RE = re.compile(r"alr-vk: (.+?) returned (-?\d+)\s*$")
LIMIT_RE = re.compile(r"alr-vk: handle limit reached in (\S+)")
INVALID_OBJECT_RE = re.compile(r"alr-vk: (\S+) invalid object (\d+) type (\d+)")
INVALID_PACKET_RE = re.compile(r"alr-vk: invalid packet op=(\d+) offset=(\d+) size=(\d+)")
GUEST_FAIL_RE = re.compile(r"ALR-VK:?\s+bridge failure op=(\d+) offset=(\d+)")
DEVICE_RE = re.compile(r"alr-vk: (.+?) \(Vulkan (\d+)\.(\d+)\)")

# At most six ops are printed per profile report, and they are partial totals.
NOTES = [
    "Token slots are a cumulative handle high-water mark; the bridge recycles "
    "slots and never lowers this counter, so growth alone is not evidence of a leak.",
    "The reads/replies/bytes counters are per-report interval totals that reset "
    "at every profile report; legacy logs may omit them entirely.",
    "Reads count socket recv calls, not requests: batching can serve several "
    "packets per read, and deferred calls/releases intentionally skip replies.",
    "Allocation lines only cover vkAllocateMemory calls >=1 MiB, have no "
    "timestamps, and there are no free lines; totals are cumulative allocated "
    "bytes, not live memory, so they cannot establish a leak.",
    "Per-operation handler rows contain at most the six largest operations in "
    "each interval; per-op totals are a lower bound and the remainder is "
    "reported as unreported_calls/unreported_handler_ms.",
    "Queue-submission milestones are printed every 100 submissions starting at "
    "1; a counter reset starts a new run, while any other non-100 step is flagged.",
]


def _num(text):
    if text is None:
        return None
    value = float(text)
    return int(value) if value.is_integer() else value


def _round(value, digits=3):
    return None if value is None else round(value, digits)


def _percentile(values, pct):
    """Nearest-rank percentile; returns None for an empty input."""
    if not values:
        return None
    ordered = sorted(values)
    idx = max(0, min(len(ordered) - 1, int(math.ceil(pct / 100.0 * len(ordered))) - 1))
    return ordered[idx]


def parse_text(text, source="<text>"):
    """Parse one log text into ordered events. Tolerates old log formats."""
    events = []
    lines = []
    for lineno, raw in enumerate(text.splitlines(), 1):
        stripped = raw.strip()
        if not stripped:
            continue
        if raw[:1] in " \t" and lines and "in handlers" in lines[-1][1] and "=" in stripped:
            lines[-1] = (lines[-1][0], lines[-1][1] + " " + stripped)
        else:
            lines.append((lineno, raw))

    for lineno, line in lines:
        m = PROFILE_RE.search(line)
        if m:
            rest = line[m.end():].strip().lstrip(",").strip()
            ops = {}
            for op_m in OP_RE.finditer(rest):
                name = op_m.group(1)
                ops[name] = (_num(op_m.group(2)), _num(op_m.group(3)))
            reads_m = READS_RE.search(rest)
            replies_m = REPLIES_RE.search(rest)
            bytes_m = BYTES_RE.search(rest)
            events.append({
                "kind": "sample",
                "source": source,
                "line": lineno,
                "elapsed_ms": _num(m.group("elapsed")),
                "calls": int(m.group("calls")),
                "handler_ms": _num(m.group("handler")),
                "token_slots": int(m.group("tokens")) if m.group("tokens") is not None else None,
                "ops": ops,
                "reads": int(reads_m.group(1)) if reads_m else None,
                "replies": int(replies_m.group(1)) if replies_m else None,
                "bytes": int(bytes_m.group(1)) if bytes_m else None,
                "raw": line.strip(),
            })
            continue

        m = ALLOC_RE.search(line)
        if m:
            events.append({
                "kind": "alloc", "source": source, "line": lineno,
                "id": int(m.group(1)), "type": int(m.group(2)), "size": int(m.group(3)),
                "raw": line.strip(),
            })
            continue

        m = SUBMIT_RE.search(line)
        if m:
            events.append({
                "kind": "submission", "source": source, "line": lineno,
                "count": int(m.group(1)), "raw": line.strip(),
            })
            continue

        m = RESULT_RE.search(line)
        if m:
            events.append({
                "kind": "failure", "source": source, "line": lineno,
                "signature_kind": "vk_result", "op": m.group(1),
                "code": int(m.group(2)),
                "signature": "%s returned %d" % (m.group(1), int(m.group(2))),
                "raw": line.strip(),
            })
            continue

        m = LIMIT_RE.search(line)
        if m:
            events.append({
                "kind": "failure", "source": source, "line": lineno,
                "signature_kind": "handle_limit", "op": m.group(1),
                "signature": "handle limit reached in %s" % m.group(1),
                "raw": line.strip(),
            })
            continue

        m = INVALID_OBJECT_RE.search(line)
        if m:
            events.append({
                "kind": "failure", "source": source, "line": lineno,
                "signature_kind": "invalid_object", "op": m.group(1),
                "object": int(m.group(2)), "type": int(m.group(3)),
                "signature": "%s invalid object type %s" % (m.group(1), m.group(3)),
                "raw": line.strip(),
            })
            continue

        m = INVALID_PACKET_RE.search(line)
        if m:
            events.append({
                "kind": "failure", "source": source, "line": lineno,
                "signature_kind": "invalid_packet",
                "op": int(m.group(1)), "offset": int(m.group(2)), "size": int(m.group(3)),
                "signature": "invalid packet op=%s offset=%s size=%s" % m.groups(),
                "raw": line.strip(),
            })
            continue

        m = GUEST_FAIL_RE.search(line)
        if m:
            events.append({
                "kind": "failure", "source": source, "line": lineno,
                "signature_kind": "guest_bridge_failure",
                "op": int(m.group(1)), "offset": int(m.group(2)),
                "signature": "guest bridge failure op=%s offset=%s" % m.groups(),
                "raw": line.strip(),
            })
            continue

        m = DEVICE_RE.search(line)
        if m:
            events.append({
                "kind": "device", "source": source, "line": lineno,
                "device": m.group(1), "vulkan": "%s.%s" % (m.group(2), m.group(3)),
                "raw": line.strip(),
            })
            continue

    return events


def _has_events(run):
    return bool(run["samples"] or run["allocations"] or run["failures"] or
                run["submissions"] or run["device"])


def analyze_sources(sources):
    """Analyze (source_name, text) pairs into run-segmented summaries."""
    runs = []
    run_boundaries = []
    counter_resets = []
    cur = None

    def start_run(source, reason, line, kind):
        nonlocal cur
        existed = cur is not None and _has_events(cur)
        cur = {
            "index": len(runs) + 1,
            "source": source,
            "start_reason": reason,
            "start_line": line,
            "device": None,
            "samples": [],
            "allocations": [],
            "failures": [],
            "submissions": [],
            "event_anomalies": [],
        }
        runs.append(cur)
        if existed and kind:
            record = {
                "kind": kind, "source": source, "line": line,
                "reason": reason, "new_run": cur["index"],
            }
            run_boundaries.append(record)
            if kind in ("token_slots_decrease", "submission_reset"):
                counter_resets.append(record)
        return cur

    for source, text in sources:
        events = parse_text(text, source)
        first_event = True
        for ev in events:
            if first_event and cur is not None and _has_events(cur):
                start_run(source, "new log source %s" % source, ev["line"], "source")
            first_event = False
            if cur is None:
                start_run(source, "log start", ev["line"], None)

            kind = ev["kind"]
            if kind == "device":
                if _has_events(cur):
                    start_run(source, "device reinitialization", ev["line"], "device")
                cur["device"] = {
                    "name": ev["device"], "vulkan": ev["vulkan"],
                    "source": source, "line": ev["line"],
                }
            elif kind == "sample":
                prev_tokens = None
                if cur["samples"]:
                    prev_tokens = cur["samples"][-1]["token_slots"]
                tokens = ev["token_slots"]
                if prev_tokens is not None and tokens is not None and tokens < prev_tokens:
                    start_run(
                        source,
                        "token high-water reset (%d -> %d)" % (prev_tokens, tokens),
                        ev["line"], "token_slots_decrease",
                    )
                cur["samples"].append(ev)
            elif kind == "alloc":
                cur["allocations"].append(ev)
            elif kind == "failure":
                cur["failures"].append(ev)
            elif kind == "submission":
                if cur["submissions"]:
                    prev = cur["submissions"][-1]["count"]
                    count = ev["count"]
                    if count < prev or (count == 1 and prev > 1):
                        start_run(
                            source,
                            "queue submission counter reset (%d -> %d)" % (prev, count),
                            ev["line"], "submission_reset",
                        )
                    elif count == prev:
                        cur["event_anomalies"].append({
                            "kind": "duplicate_submission_milestone",
                            "source": source, "line": ev["line"], "count": count,
                        })
                cur["submissions"].append(ev)

    summaries = [summarize_run(run) for run in runs if _has_events(run)]
    for index, run_summary in enumerate(summaries, 1):
        run_summary["run"] = index

    total_alloc_bytes = sum(r["allocations"]["total_bytes"] for r in summaries)
    total_failures = sum(r["failures"]["total"] for r in summaries)
    total_calls = sum(r["calls"] for r in summaries)
    total_handler = sum(r["handler_ms"] for r in summaries)
    total_samples = sum(r["samples"] for r in summaries)
    legacy_samples = sum(r["legacy_samples"] for r in summaries)
    missing_token = sum(r["missing_token_slot_samples"] for r in summaries)
    total_duration = sum(r["duration_ms"] for r in summaries)

    summary = {
        "runs": summaries,
        "run_boundaries": run_boundaries,
        "counter_resets": counter_resets,
        "totals": {
            "runs": len(summaries),
            "samples": total_samples,
            "legacy_samples": legacy_samples,
            "missing_token_slot_samples": missing_token,
            "duration_ms": _round(total_duration),
            "calls": total_calls,
            "handler_ms": _round(total_handler),
            "allocations_count": sum(r["allocations"]["count"] for r in summaries),
            "allocations_bytes": total_alloc_bytes,
            "failures": total_failures,
            "has_failures": total_failures > 0,
        },
        "notes": list(NOTES),
    }
    return summary


def _sum_optional(samples, field):
    present = [s for s in samples if s.get(field) is not None]
    if not present:
        return None, 0, None
    total = sum(s[field] for s in present)
    duration_ms = sum(s["elapsed_ms"] for s in present)
    calls = sum(s["calls"] for s in present)
    return total, duration_ms, calls


def summarize_run(run):
    samples = run["samples"]
    duration_ms = sum(s["elapsed_ms"] for s in samples)
    duration_s = duration_ms / 1000.0 if duration_ms > 0 else 0.0
    calls = sum(s["calls"] for s in samples)
    handler_ms = sum(s["handler_ms"] for s in samples)

    op_totals = {}
    shown_calls = 0
    shown_handler = 0.0
    for sample in samples:
        for name, (count, ms) in sample["ops"].items():
            entry = op_totals.setdefault(name, {"calls": 0, "handler_ms": 0.0, "samples": 0})
            entry["calls"] += count
            entry["handler_ms"] += ms
            entry["samples"] += 1
            shown_calls += count
            shown_handler += ms

    op_rows = []
    for name, entry in op_totals.items():
        op_rows.append({
            "name": name,
            "calls": entry["calls"],
            "handler_ms": _round(entry["handler_ms"]),
            "mean_ms_per_call": _round(entry["handler_ms"] / entry["calls"]) if entry["calls"] else None,
            "share_of_handler_pct": _round(100.0 * entry["handler_ms"] / handler_ms)
            if handler_ms > 0 else None,
            "samples_seen": entry["samples"],
        })
    op_rows.sort(key=lambda row: (-row["handler_ms"], -row["calls"], row["name"]))

    token_samples = [s for s in samples if s["token_slots"] is not None]
    token_summary = None
    if token_samples:
        first = token_samples[0]["token_slots"]
        last = token_samples[-1]["token_slots"]
        peak = max(s["token_slots"] for s in token_samples)
        first_idx = next(i for i, s in enumerate(samples) if s["token_slots"] is not None)
        last_idx = max(i for i, s in enumerate(samples) if s["token_slots"] is not None)
        span_samples = samples[first_idx + 1:last_idx + 1]
        growth = last - first
        span_ms = sum(s["elapsed_ms"] for s in span_samples)
        span_calls = sum(s["calls"] for s in span_samples)
        token_summary = {
            "samples": len(token_samples),
            "first": first,
            "last": last,
            "max": peak,
            "growth": growth,
            "growth_per_second": _round(growth / (span_ms / 1000.0))
            if span_ms > 0 else None,
            "growth_per_million_calls": _round(growth * 1e6 / span_calls)
            if span_calls > 0 else None,
            "percent_of_limit": _round(100.0 * peak / LIMIT),
            "note": "high-water only; not a leak by itself",
        }

    reads_sum, reads_duration_ms, reads_calls = _sum_optional(samples, "reads")
    replies_sum, replies_duration_ms, replies_calls = _sum_optional(samples, "replies")
    bytes_sum, bytes_duration_ms, bytes_calls = _sum_optional(samples, "bytes")

    def rate(total, duration):
        return _round(total / (duration / 1000.0)) if total is not None and duration > 0 else None

    counter_summary = {
        "reads": reads_sum,
        "replies": replies_sum,
        "bytes": bytes_sum,
        "reads_per_second": rate(reads_sum, reads_duration_ms),
        "replies_per_second": rate(replies_sum, replies_duration_ms),
        "bytes_per_second": rate(bytes_sum, bytes_duration_ms),
        "mib_per_second": _round(bytes_sum / (bytes_duration_ms / 1000.0) / (1024.0 * 1024.0))
        if bytes_sum is not None and bytes_duration_ms > 0 else None,
        "reads_per_call": _round(reads_sum / reads_calls) if reads_sum is not None and reads_calls else None,
        "replies_per_call": _round(replies_sum / replies_calls)
        if replies_sum is not None and replies_calls else None,
        "replies_per_read": _round(replies_sum / reads_sum)
        if replies_sum is not None and reads_sum else None,
        "bytes_per_read": _round(bytes_sum / reads_sum)
        if bytes_sum is not None and reads_sum else None,
        "samples_with_reads": sum(1 for s in samples if s["reads"] is not None),
        "samples_with_replies": sum(1 for s in samples if s["replies"] is not None),
        "samples_with_bytes": sum(1 for s in samples if s["bytes"] is not None),
    }

    allocations_by_type = {}
    for alloc in run["allocations"]:
        key = str(alloc["type"])
        entry = allocations_by_type.setdefault(key, {"type": alloc["type"], "count": 0, "bytes": 0})
        entry["count"] += 1
        entry["bytes"] += alloc["size"]
    largest = max(run["allocations"], key=lambda a: a["size"], default=None)
    allocation_summary = {
        "count": len(run["allocations"]),
        "total_bytes": sum(a["size"] for a in run["allocations"]),
        "by_type": [allocations_by_type[k] for k in sorted(allocations_by_type, key=int)],
        "largest": {
            "id": largest["id"], "type": largest["type"], "size": largest["size"]
        } if largest else None,
        "note": "cumulative allocation log lines only; no free records",
    }

    failure_counts = {}
    failure_details = []
    for failure in run["failures"]:
        signature = failure["signature"]
        failure_counts[signature] = failure_counts.get(signature, 0) + 1
        failure_details.append({
            "kind": failure["signature_kind"], "signature": signature,
            "source": failure["source"], "line": failure["line"],
        })
    failure_summary = {
        "total": len(run["failures"]),
        "by_signature": failure_counts,
        "details": failure_details,
    }

    submissions = [s["count"] for s in run["submissions"]]
    submission_gaps = []
    for prev, curr in zip(submissions, submissions[1:]):
        if curr - prev > SUBMIT_STEP:
            submission_gaps.append({"previous": prev, "current": curr, "delta": curr - prev})
    submission_summary = {
        "milestones": submissions,
        "first": submissions[0] if submissions else None,
        "last": submissions[-1] if submissions else None,
        "gaps": submission_gaps,
    }

    handler_values = [s["handler_ms"] for s in samples]
    shares = [100.0 * s["handler_ms"] / s["elapsed_ms"] for s in samples if s["elapsed_ms"] > 0]
    zero_progress = [
        {"source": s["source"], "line": s["line"], "elapsed_ms": s["elapsed_ms"]}
        for s in samples if s["calls"] == 0 and s["elapsed_ms"] > 0
    ]
    legacy_samples = sum(
        1 for s in samples
        if s["reads"] is None and s["replies"] is None and s["bytes"] is None
    )
    missing_token = sum(1 for s in samples if s["token_slots"] is None)

    anomalies = list(run["event_anomalies"])
    if submission_gaps:
        anomalies.append({"kind": "submission_milestone_gap", "gaps": submission_gaps})
    if zero_progress:
        anomalies.append({"kind": "zero_progress_intervals", "count": len(zero_progress),
                          "intervals": zero_progress})

    unreported_calls = max(0, calls - shown_calls)
    unreported_handler = max(0.0, handler_ms - shown_handler)

    return {
        "run": run["index"],
        "source": run["source"],
        "start_reason": run["start_reason"],
        "start_line": run["start_line"],
        "device": run["device"],
        "samples": len(samples),
        "legacy_samples": legacy_samples,
        "missing_token_slot_samples": missing_token,
        "duration_ms": _round(duration_ms),
        "duration_s": _round(duration_s),
        "calls": calls,
        "calls_per_second": _round(calls / duration_s) if duration_s > 0 else None,
        "handler_ms": _round(handler_ms),
        "handler_ms_per_second": _round(handler_ms / duration_s) if duration_s > 0 else None,
        "handler_ms_per_call": _round(handler_ms / calls) if calls else None,
        "handler_ms_p50": _round(_percentile(handler_values, 50)),
        "handler_ms_p95": _round(_percentile(handler_values, 95)),
        "handler_ms_p99": _round(_percentile(handler_values, 99)),
        "handler_share_pct_p50": _round(_percentile(shares, 50)),
        "handler_share_pct_p95": _round(_percentile(shares, 95)),
        "handler_share_pct_p99": _round(_percentile(shares, 99)),
        "handler_ops": op_rows,
        "unreported_calls": unreported_calls,
        "unreported_handler_ms": _round(unreported_handler),
        "token_high_water": token_summary,
        "counters": counter_summary,
        "allocations": allocation_summary,
        "failures": failure_summary,
        "submissions": submission_summary,
        "zero_progress_intervals": zero_progress,
        "anomalies": anomalies,
    }


def format_summary(summary, top=8):
    lines = []
    totals = summary["totals"]
    lines.append(
        "ALR_VK_PROFILE summary: %d run(s), %d interval(s), %d legacy interval(s), "
        "%d failure(s), %.1f s analyzed"
        % (totals["runs"], totals["samples"], totals["legacy_samples"],
           totals["failures"], totals["duration_ms"] / 1000.0)
    )
    for run in summary["runs"]:
        lines.append("")
        lines.append("Run %d [%s] start=%s line=%s" % (
            run["run"], run["source"], run["start_reason"], run["start_line"]))
        if run["device"]:
            lines.append("  device: %s (Vulkan %s)" % (
                run["device"]["name"], run["device"]["vulkan"]))
        lines.append(
            "  duration=%.3f s samples=%d legacy=%d calls=%d (%.1f/s) "
            "handler=%.3f ms (%.3f ms/s, %.3f ms/call; interval p50/p95/p99="
            "%s/%s/%s ms, share p50/p95/p99=%s/%s/%s%%)"
            % (run["duration_ms"] / 1000.0, run["samples"], run["legacy_samples"],
               run["calls"], run["calls_per_second"] or 0.0,
               run["handler_ms"], run["handler_ms_per_second"] or 0.0,
               run["handler_ms_per_call"] or 0.0,
               run["handler_ms_p50"], run["handler_ms_p95"], run["handler_ms_p99"],
               run["handler_share_pct_p50"], run["handler_share_pct_p95"],
               run["handler_share_pct_p99"])
        )
        tok = run["token_high_water"]
        if tok:
            lines.append(
                "  token high-water: first=%d last=%d max=%d growth=%+d "
                "(rate=%s/s, %s per M calls, %.2f%% of limit; not a leak by itself)"
                % (tok["first"], tok["last"], tok["max"], tok["growth"],
                   tok["growth_per_second"], tok["growth_per_million_calls"],
                   tok["percent_of_limit"])
            )
        else:
            lines.append("  token high-water: absent in log")

        counters = run["counters"]
        if counters["samples_with_reads"] or counters["samples_with_replies"] or counters["samples_with_bytes"]:
            lines.append(
                "  counters: reads=%s (%s/s) replies=%s (%s/s) bytes=%s (%s MiB/s); "
                "reads/call=%s replies/call=%s replies/read=%s bytes/read=%s"
                % (counters["reads"], counters["reads_per_second"],
                   counters["replies"], counters["replies_per_second"],
                   counters["bytes"], counters["mib_per_second"],
                   counters["reads_per_call"], counters["replies_per_call"],
                   counters["replies_per_read"], counters["bytes_per_read"])
            )
        else:
            lines.append("  counters: absent (legacy log)")

        alloc = run["allocations"]
        lines.append(
            "  allocations: count=%d total=%.2f MiB by_type=%s largest=%s "
            "(cumulative alloc log, no free records)"
            % (alloc["count"], alloc["total_bytes"] / (1024.0 * 1024.0),
               {str(t["type"]): [t["count"], t["bytes"]] for t in alloc["by_type"]},
               alloc["largest"])
        )

        subs = run["submissions"]
        if subs["milestones"]:
            lines.append(
                "  queue submissions: first=%s last=%s milestones=%d gaps=%s"
                % (subs["first"], subs["last"], len(subs["milestones"]), subs["gaps"])
            )

        fail = run["failures"]
        lines.append("  failures: %d %s" % (fail["total"], fail["by_signature"]))
        if run["handler_ops"]:
            lines.append("  top handlers (shown rows are top-6 partial; unreported %.1f ms / %d calls):"
                         % (run["unreported_handler_ms"], run["unreported_calls"]))
            for row in run["handler_ops"][:top]:
                lines.append(
                    "    %-42s calls=%-8d handler=%.3f ms mean=%.4f ms share=%s%%"
                    % (row["name"], row["calls"], row["handler_ms"],
                       row["mean_ms_per_call"] or 0.0, row["share_of_handler_pct"])
                )
        elif run["samples"]:
            lines.append("  top handlers: none reported in log")
        if run["anomalies"]:
            for anomaly in run["anomalies"]:
                lines.append("  anomaly: %s" % anomaly)
        lines.append("  interval anomalies: zero_progress=%d" % len(run["zero_progress_intervals"]))

    if summary["counter_resets"]:
        lines.append("")
        lines.append("Counter resets / run boundaries:")
        for reset in summary["counter_resets"]:
            lines.append(
                "  %s at %s:%s -> run %d (%s)"
                % (reset["kind"], reset["source"], reset["line"],
                   reset["new_run"], reset["reason"])
            )
    lines.append("")
    lines.append("Notes:")
    for note in summary["notes"]:
        lines.append("  - " + note)
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description="Offline ALR_VK_PROFILE log analyzer")
    parser.add_argument("logs", nargs="+", help="profile log file(s)")
    parser.add_argument("--json", action="store_true", help="emit JSON instead of text")
    parser.add_argument("--top", type=int, default=8, help="top handler rows in text output")
    args = parser.parse_args(argv)

    sources = []
    for path in args.logs:
        with open(path, "r", encoding="utf-8", errors="replace") as handle:
            sources.append((path, handle.read()))
    summary = analyze_sources(sources)
    if args.json:
        print(json.dumps(summary, indent=2, sort_keys=True))
    else:
        print(format_summary(summary, top=max(1, args.top)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
