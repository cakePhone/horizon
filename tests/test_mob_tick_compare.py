import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class MobTickCompareTests(unittest.TestCase):
    def compare_workloads(self, base, branch):
        script = Path(__file__).resolve().parents[1] / "tools" / "mob_tick_compare.py"
        with tempfile.TemporaryDirectory() as directory:
            reports = [Path(directory) / "base.json", Path(directory) / "branch.json"]
            for path, config, median in zip(reports, (base, branch), (100, 75)):
                report = {
                    "deterministic": True,
                    "phases": {"total": {"median_ns_per_tick": median}},
                    **config,
                }
                path.write_text(json.dumps(report), encoding="utf-8")
            return subprocess.run([sys.executable, "-X", "utf8", "-B", str(script), *map(str, reports)],
                                  capture_output=True, encoding="utf-8", timeout=15)

    def test_comparison_rejects_mismatched_workloads(self):
        base = {
            "benchmark": "mob_tick_bench", "seed": 1234, "mobs": 1500,
            "ticks_per_repeat": 80, "warmup_ticks": 20, "spawning": True,
            "idle_percent": 30,
        }
        for field, value in (
            ("benchmark", "other_bench"), ("seed", -1234), ("mobs", 750),
            ("ticks_per_repeat", 10), ("warmup_ticks", 0), ("spawning", False),
            ("idle_percent", 0),
        ):
            with self.subTest(field=field):
                result = self.compare_workloads(base, {**base, field: value})
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertIn(field, result.stderr)
                self.assertIn("base.json", result.stderr)
                self.assertIn("branch.json", result.stderr)

    def test_comparison_rejects_one_sided_missing_workload_fields(self):
        base = {
            "benchmark": "mob_tick_bench", "seed": 1234, "mobs": 1500,
            "ticks_per_repeat": 80, "warmup_ticks": 20, "spawning": True,
        }
        for field in base:
            missing = {name: value for name, value in base.items() if name != field}
            for first, second, missing_file in ((missing, base, "base.json"),
                                                (base, missing, "branch.json")):
                with self.subTest(field=field, missing_file=missing_file):
                    result = self.compare_workloads(first, second)
                    self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                    self.assertEqual(result.stdout, "")
                    self.assertIn(field, result.stderr)
                    self.assertIn(missing_file, result.stderr)
                    self.assertIn("missing", result.stderr)

    def test_historical_idle_default_is_zero(self):
        # The original producer emitted no idle_percent and all fixture mobs ticked.
        old = {
            "benchmark": "mob_tick_bench", "seed": 1234, "mobs": 1500,
            "ticks_per_repeat": 80, "warmup_ticks": 20, "spawning": True,
        }
        active = {**old, "idle_percent": 0}
        idle = {**old, "idle_percent": 60}
        for first, second in ((old, old), (old, active), (active, old)):
            with self.subTest(first=first, second=second):
                result = self.compare_workloads(first, second)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("-25.00%", result.stdout)
        for first, second in ((old, idle), (idle, old)):
            with self.subTest(first=first, second=second):
                result = self.compare_workloads(first, second)
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertIn("idle_percent", result.stderr)

    def test_repeat_count_and_outcomes_do_not_define_workload(self):
        config = {
            "benchmark": "mob_tick_bench", "seed": 1234, "mobs": 1500,
            "ticks_per_repeat": 80, "warmup_ticks": 20, "spawning": True,
            "idle_percent": 30,
        }
        result = self.compare_workloads(
            {**config, "repeats": 10, "repeat_hash": "old", "repeat_entities": 1501},
            {**config, "repeats": 15, "repeat_hash": "new", "repeat_entities": 1502},
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("-25.00%", result.stdout)

    def test_missing_phase_is_still_printed(self):
        base = {"phases": {"total": {"median_ns_per_tick": 100},
                           "removed": {"median_ns_per_tick": 20}}}
        branch = {"phases": {"total": {"median_ns_per_tick": 75},
                             "added": {"median_ns_per_tick": 10}}}
        result = self.compare_workloads(base, branch)
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = [line.split() for line in result.stdout.splitlines()[1:]]
        self.assertIn(["removed", "20", "-", "-"], rows)
        self.assertIn(["added", "-", "10", "-"], rows)

    def test_comparison_rejects_reports_with_divergent_repeats(self):
        script = Path(__file__).resolve().parents[1] / "tools" / "mob_tick_compare.py"
        with tempfile.TemporaryDirectory() as directory:
            reports = [Path(directory) / "base.json", Path(directory) / "branch.json"]
            command = [sys.executable, "-X", "utf8", "-B", str(script), *map(str, reports)]
            for flags, invalid in (((False, True), 0), ((True, False), 1),
                                   ((True, True), None), ((None, None), None)):
                with self.subTest(deterministic=flags):
                    for path, deterministic, median in zip(reports, flags, (100, 75)):
                        report = {"phases": {"total": {"median_ns_per_tick": median}}}
                        if deterministic is not None:
                            report["deterministic"] = deterministic
                        path.write_text(json.dumps(report), encoding="utf-8")
                    result = subprocess.run(command, capture_output=True, encoding="utf-8", timeout=15)
                    if invalid is None:
                        self.assertEqual(result.returncode, 0, result.stderr)
                        self.assertIn("-25.00%", result.stdout)
                    else:
                        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                        self.assertEqual(result.stdout, "")
                        self.assertIn(str(reports[invalid]), result.stderr)
                        self.assertIn("repeats diverged", result.stderr)

    def test_zero_baseline_distinguishes_new_cost_from_unchanged(self):
        script = Path(__file__).resolve().parents[1] / "tools" / "mob_tick_compare.py"
        with tempfile.TemporaryDirectory() as directory:
            reports = [Path(directory) / "base.json", Path(directory) / "branch.json"]
            for path, median in zip(reports, (0, 75)):
                report = {"phases": {"idle": {"median_ns_per_tick": 0},
                                     "active": {"median_ns_per_tick": median}}}
                path.write_text(json.dumps(report), encoding="utf-8")
            result = subprocess.run([sys.executable, str(script), *reports],
                                    capture_output=True, encoding="utf-8", timeout=15)
            self.assertEqual(result.returncode, 0, result.stderr)
            rows = [line.split() for line in result.stdout.splitlines()[1:]]
            self.assertEqual(rows, [["active", "0", "75", "new"], ["idle", "0", "0", "+0.00%"]])
