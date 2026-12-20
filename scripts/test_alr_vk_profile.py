#!/usr/bin/env python3
"""Synthetic stdlib tests for alr_vk_profile. Run: python3 -m unittest -v test_alr_vk_profile"""
import json
import os
import subprocess
import sys
import tempfile
import unittest

import alr_vk_profile as analyzer

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "alr_vk_profile.py")


class AnalyzerTests(unittest.TestCase):
    def test_modern_profile_rates_ops_and_not_leak_note(self):
        log = """\
alr-vk: NVIDIA GeForce GTX 1060 (Vulkan 1.4)
alr-vk: 2000.0 ms, 1000 calls, 50.0 ms in handlers, 40 token slots vkWaitForFences=20/30.00ms vkQueueSubmit=10/20.00ms reads=20 replies=5 bytes=4096
alr-vk: 1 queue submissions
alr-vk: 2000.0 ms, 2000 calls, 120.0 ms in handlers, 55 token slots vkWaitForFences=40/60.00ms vkQueueSubmit=20/60.00ms reads=40 replies=9 bytes=8192
alr-vk: 101 queue submissions
"""
        summary = analyzer.analyze_sources([("modern.log", log)])
        self.assertEqual(len(summary["runs"]), 1)
        run = summary["runs"][0]
        self.assertEqual(run["samples"], 2)
        self.assertEqual(run["legacy_samples"], 0)
        self.assertEqual(run["duration_ms"], 4000.0)
        self.assertEqual(run["calls"], 3000)
        self.assertEqual(run["handler_ms"], 170.0)
        self.assertAlmostEqual(run["handler_ms_per_call"], 170.0 / 3000, places=3)
        self.assertAlmostEqual(run["handler_ms_per_second"], 42.5)

        counter = run["counters"]
        self.assertEqual(counter["reads"], 60)
        self.assertEqual(counter["replies"], 14)
        self.assertEqual(counter["bytes"], 12288)
        self.assertAlmostEqual(counter["reads_per_second"], 15.0)
        self.assertAlmostEqual(counter["replies_per_second"], 3.5)
        self.assertAlmostEqual(counter["bytes_per_second"], 3072.0)
        self.assertAlmostEqual(counter["replies_per_read"], 14 / 60, places=3)
        self.assertAlmostEqual(counter["bytes_per_read"], 12288 / 60, places=3)

        token = run["token_high_water"]
        self.assertEqual(token["first"], 40)
        self.assertEqual(token["last"], 55)
        self.assertEqual(token["max"], 55)
        self.assertEqual(token["growth"], 15)
        self.assertAlmostEqual(token["growth_per_second"], 15 / 2.0)
        self.assertEqual(token["samples"], 2)
        self.assertIn("not a leak", token["note"])
        self.assertTrue(any("not evidence of a leak" in n or "not by itself" in n
                            for n in summary["notes"]))

        ops = {row["name"]: row for row in run["handler_ops"]}
        self.assertEqual(ops["vkWaitForFences"]["calls"], 60)
        self.assertAlmostEqual(ops["vkWaitForFences"]["handler_ms"], 90.0)
        self.assertAlmostEqual(ops["vkWaitForFences"]["mean_ms_per_call"], 1.5)
        self.assertEqual(ops["vkQueueSubmit"]["calls"], 30)
        self.assertAlmostEqual(ops["vkQueueSubmit"]["handler_ms"], 80.0)
        self.assertEqual(run["submissions"]["milestones"], [1, 101])
        self.assertEqual(run["submissions"]["gaps"], [])
        self.assertEqual(run["failures"]["total"], 0)
        self.assertIsNotNone(run["handler_ms_p95"])
        self.assertIsNotNone(run["handler_share_pct_p99"])

        text = analyzer.format_summary(summary)
        self.assertIn("Run 1", text)
        self.assertIn("not a leak by itself", text)
        json.dumps(summary)  # must be JSON serializable

    def test_old_logs_without_counters_and_without_token_slots(self):
        log = """\
alr-vk: 1500.0 ms, 300 calls, 30.0 ms in handlers, 12 token slots vkWaitForFences=3/6.00ms
alr-vk: 500.0 ms, 100 calls, 10.0 ms in handlers vkFoo=1/0.50ms
"""
        summary = analyzer.analyze_sources([("old.log", log)])
        run = summary["runs"][0]
        self.assertEqual(run["samples"], 2)
        self.assertEqual(run["legacy_samples"], 2)
        self.assertEqual(run["missing_token_slot_samples"], 1)
        self.assertIsNone(run["counters"]["reads"])
        self.assertIsNone(run["counters"]["replies"])
        self.assertIsNone(run["counters"]["bytes"])
        self.assertIsNone(run["counters"]["reads_per_second"])
        self.assertEqual(run["calls"], 400)
        self.assertEqual(run["handler_ms"], 40.0)
        token = run["token_high_water"]
        self.assertEqual(token["first"], 12)
        self.assertEqual(token["last"], 12)
        self.assertEqual(token["growth"], 0)
        self.assertEqual(token["samples"], 1)
        ops = {row["name"]: row for row in run["handler_ops"]}
        self.assertIn("vkFoo", ops)
        self.assertEqual(ops["vkFoo"]["calls"], 1)
        self.assertIn("absent (legacy log)", analyzer.format_summary(summary))

    def test_partial_counters_and_legacy_interval_rates(self):
        log = """\
alr-vk: 2000.0 ms, 100 calls, 5.0 ms in handlers, 5 token slots reads=20 replies=4 bytes=1000
alr-vk: 3000.0 ms, 100 calls, 5.0 ms in handlers, 5 token slots
"""
        summary = analyzer.analyze_sources([("mixed.log", log)])
        run = summary["runs"][0]
        self.assertEqual(run["samples"], 2)
        self.assertEqual(run["legacy_samples"], 1)
        self.assertAlmostEqual(run["counters"]["reads_per_second"], 10.0)
        self.assertAlmostEqual(run["counters"]["replies_per_second"], 2.0)
        self.assertAlmostEqual(run["counters"]["bytes_per_second"], 500.0)
        self.assertAlmostEqual(run["counters"]["replies_per_call"], 0.04)

    def test_allocations_failures_and_signatures(self):
        log = """\
alr-vk: alloc id=3 type=0 size=8388608
alr-vk: alloc id=4 type=0 size=2097152
alr-vk: alloc id=9 type=2 size=4194304
alr-vk: vkQueueSubmit returned -4
alr-vk: vkQueueSubmit returned -4
alr-vk: handle limit reached in vkCreateBuffer
alr-vk: vkBindBufferMemory invalid object 99 type 3
alr-vk: invalid packet op=12 offset=8 size=4096
ALR-VK: bridge failure op=7 offset=1234
"""
        summary = analyzer.analyze_sources([("fail.log", log)])
        run = summary["runs"][0]
        alloc = run["allocations"]
        self.assertEqual(alloc["count"], 3)
        self.assertEqual(alloc["total_bytes"], 14680064)
        self.assertEqual(alloc["largest"], {"id": 3, "type": 0, "size": 8388608})
        by_type = {row["type"]: row for row in alloc["by_type"]}
        self.assertEqual(by_type[0]["count"], 2)
        self.assertEqual(by_type[0]["bytes"], 10485760)
        self.assertEqual(by_type[2]["count"], 1)
        self.assertEqual(by_type[2]["bytes"], 4194304)

        fail = run["failures"]
        self.assertEqual(fail["total"], 6)
        self.assertEqual(fail["by_signature"]["vkQueueSubmit returned -4"], 2)
        self.assertEqual(fail["by_signature"]["handle limit reached in vkCreateBuffer"], 1)
        self.assertEqual(fail["by_signature"]["vkBindBufferMemory invalid object type 3"], 1)
        self.assertEqual(fail["by_signature"]["invalid packet op=12 offset=8 size=4096"], 1)
        self.assertEqual(fail["by_signature"]["guest bridge failure op=7 offset=1234"], 1)
        self.assertTrue(summary["totals"]["has_failures"])

    def test_counter_resets_split_runs_and_do_not_sum_high_water_across(self):
        log = """\
alr-vk: 2000.0 ms, 1000 calls, 10.0 ms in handlers, 100 token slots reads=100 replies=50 bytes=10000
alr-vk: 1 queue submissions
alr-vk: 101 queue submissions
alr-vk: 2000.0 ms, 1000 calls, 10.0 ms in handlers, 10 token slots reads=100 replies=50 bytes=10000
alr-vk: 1 queue submissions
alr-vk: 101 queue submissions
alr-vk: 201 queue submissions
alr-vk: 1 queue submissions
alr-vk: 2000.0 ms, 500 calls, 5.0 ms in handlers, 20 token slots reads=50 replies=25 bytes=5000
"""
        summary = analyzer.analyze_sources([("reset.log", log)])
        self.assertEqual(len(summary["runs"]), 3)
        self.assertEqual(summary["totals"]["calls"], 2500)
        self.assertEqual(summary["runs"][0]["token_high_water"]["first"], 100)
        self.assertEqual(summary["runs"][0]["token_high_water"]["last"], 100)
        self.assertEqual(summary["runs"][1]["token_high_water"]["first"], 10)
        self.assertEqual(summary["runs"][1]["token_high_water"]["last"], 10)
        self.assertEqual(summary["runs"][2]["token_high_water"]["first"], 20)
        self.assertEqual(summary["runs"][2]["token_high_water"]["last"], 20)
        kinds = [r["kind"] for r in summary["counter_resets"]]
        self.assertIn("token_slots_decrease", kinds)
        self.assertIn("submission_reset", kinds)
        self.assertEqual(summary["runs"][2]["token_high_water"]["growth"], 0)

    def test_device_line_starts_new_run_and_preserves_devices(self):
        log = """\
alr-vk: 1000.0 ms, 10 calls, 1.0 ms in handlers, 5 token slots reads=1 replies=1 bytes=10
alr-vk: NVIDIA A (Vulkan 1.3)
alr-vk: 1000.0 ms, 20 calls, 2.0 ms in handlers, 7 token slots reads=2 replies=1 bytes=20
"""
        summary = analyzer.analyze_sources([("devices.log", log)])
        self.assertEqual(len(summary["runs"]), 2)
        self.assertEqual(summary["runs"][0]["samples"], 1)
        self.assertIsNone(summary["runs"][0]["device"])
        self.assertEqual(summary["runs"][1]["samples"], 1)
        self.assertEqual(summary["runs"][1]["device"]["name"], "NVIDIA A")
        self.assertIn("device", [b["kind"] for b in summary["run_boundaries"]])

    def test_multiple_sources_are_separate_runs(self):
        one = "alr-vk: 1000.0 ms, 10 calls, 1.0 ms in handlers, 5 token slots reads=1 replies=1 bytes=10\n"
        two = "alr-vk: 1000.0 ms, 20 calls, 2.0 ms in handlers, 6 token slots reads=2 replies=1 bytes=20\n"
        summary = analyzer.analyze_sources([("a.log", one), ("b.log", two)])
        self.assertEqual(len(summary["runs"]), 2)
        self.assertEqual(summary["totals"]["calls"], 30)
        self.assertIn("source", [b["kind"] for b in summary["run_boundaries"]])

    def test_submission_gap_duplicate_and_zero_progress(self):
        log = """\
alr-vk: 1 queue submissions
alr-vk: 101 queue submissions
alr-vk: 101 queue submissions
alr-vk: 301 queue submissions
alr-vk: 1000.0 ms, 0 calls, 0.0 ms in handlers, 5 token slots reads=0 replies=0 bytes=0
alr-vk: 1000.0 ms, 10 calls, 5.0 ms in handlers, 5 token slots reads=2 replies=1 bytes=100
"""
        summary = analyzer.analyze_sources([("gap.log", log)])
        run = summary["runs"][0]
        self.assertEqual(run["submissions"]["milestones"], [1, 101, 101, 301])
        self.assertEqual(len(run["submissions"]["gaps"]), 1)
        self.assertEqual(run["submissions"]["gaps"][0],
                         {"previous": 101, "current": 301, "delta": 200})
        anomaly_kinds = [a["kind"] for a in run["anomalies"]]
        self.assertIn("duplicate_submission_milestone", anomaly_kinds)
        self.assertIn("submission_milestone_gap", anomaly_kinds)
        self.assertIn("zero_progress_intervals", anomaly_kinds)
        self.assertEqual(len(run["zero_progress_intervals"]), 1)

    def test_continuation_line_and_cli_json_and_text(self):
        log = (
            "alr-vk: 2000.0 ms, 100 calls, 20.0 ms in handlers, 30 token slots "
            "vkWaitForFences=4/12.00ms vkQueueSubmit=2/8.00ms\n"
            " reads=12 replies=3 bytes=2048\n"
        )
        summary = analyzer.analyze_sources([("continued.log", log)])
        run = summary["runs"][0]
        self.assertEqual(run["counters"]["reads"], 12)
        self.assertEqual(run["calls"], 100)
        ops = {row["name"]: row for row in run["handler_ops"]}
        self.assertAlmostEqual(ops["vkWaitForFences"]["handler_ms"], 12.0)

        handle = tempfile.NamedTemporaryFile("w", suffix=".log", delete=False)
        try:
            handle.write(log)
            handle.close()
            proc = subprocess.run(
                [sys.executable, SCRIPT, handle.name, "--json"],
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, check=True,
            )
            parsed = json.loads(proc.stdout)
            self.assertEqual(parsed["runs"][0]["calls"], 100)
            text_proc = subprocess.run(
                [sys.executable, SCRIPT, handle.name],
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, check=True,
            )
            self.assertIn("Run 1", text_proc.stdout)
            self.assertIn("counters:", text_proc.stdout)
        finally:
            os.unlink(handle.name)


if __name__ == "__main__":
    unittest.main()
