"""tools/ci/daily_each.py: each daily test in its own process, judged by the policy rows."""
import contextlib
import io
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tests.environment import patched_environment
from tools.ci import daily_each, daily_summary, ignored_tests

ROOT = Path(__file__).resolve().parents[1]
LOCATION = "crates/horizon-client-core/src/lib.rs:1:1"
# A stand-in for a Rust test program: `--list`, then one test by its exact name.
PROGRAM = f"""#!/usr/bin/env bash
if [ "$1" = --list ]; then
  for name in good bad crash hang known_bad known_good shaky a_token leaves noisy noisy_bad zero forged partial; do echo "a::$name: test"; done
  exit 0
fi
name=$3
noise() {{
  head -c 8100000 /dev/zero | tr '\\000' x
  echo
}}
fail() {{
  printf "thread '%s' (1) panicked at {LOCATION}:\\nthe game's own text\\ntest %s ... FAILED\\n" "$name" "$name"
  echo "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.00s"
  exit 101
}}
case "$name" in
  a::good|a::known_good|a::a_token) ;;
  a::noisy) noise ;;
  a::noisy_bad)
    printf "thread '%s' (1) panicked at {LOCATION}:\\nthe game's own text\\ntest %s ... FAILED\\n" "$name" "$name"
    noise
    exit 101 ;;
  a::zero|a::forged)
    if [ "$name" = a::forged ]; then
      echo "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.00s"
    fi
    echo "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 7 filtered out; finished in 0.00s"
    exit 0 ;;
  a::partial) echo "test result: ok. 1 passed; arbitrary text"; exit 0 ;;
  a::crash) kill -ABRT $$ ;;
  a::hang) sleep 60 ;;
  a::leaves) [ -f Cargo.toml ] && [ -f ../../Cargo.lock ] && [ ! -e left ] && touch left || fail ;;
  a::shaky) mkdir "$SHAKY" 2> /dev/null && fail ;;
  *) fail ;;
esac
echo "test $name ... ok"
echo "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.00s"
"""


def row(test, mark="daily", package="horizon-client", reference="lib"):
    return ignored_tests.Row(package, test, reference, mark, "tools/ci/ignored-tests/topic.txt")


class BuildTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("cargo"), "needs Cargo to emit library-test artifacts")
    def test_build_copies_the_test_executable_for_a_custom_library_name(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "Cargo.toml").write_text(
                '[package]\nname = "fixture"\nversion = "0.1.0"\nedition = "2024"\n'
                '[lib]\nname = "fixture_lib"\n', encoding="utf-8",
            )
            (root / "src").mkdir()
            (root / "src/lib.rs").write_text("#[test] fn smoke() {}\n", encoding="utf-8")
            program = root / "out" / ("tests.exe" if os.name == "nt" else "tests")
            with patched_environment(CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=str(root / "target")), \
                    mock.patch.object(daily_each, "ROOT", root):
                subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=root, check=True, timeout=30)
                self.assertEqual(daily_each.build("fixture", program), 0)

            listed = subprocess.check_output([str(program), "--list"], cwd=root, text=True, timeout=30)
            self.assertIn("smoke: test", listed)


class ShardWithoutRunnableTests(unittest.TestCase):
    def test_reports_removed_and_skipped_tests_even_when_none_can_run(self):
        cases = (
            (row("a::removed"), 1, ["a::removed"], []),
            (row("a::good")._replace(reason="wasm-fixture"), 0, [], ["a::good"]),
        )
        for selected, status, gone, skipped in cases:
            with self.subTest(test=selected.test), tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / "out" / "report.json"
                listing = subprocess.CompletedProcess([], 0, stdout="a::good: test\n", stderr="")
                with mock.patch.object(ignored_tests, "listed_entries", return_value=[selected]), \
                        mock.patch.object(daily_each.subprocess, "run", return_value=listing), \
                        contextlib.redirect_stdout(io.StringIO()):
                    result = daily_each.run("horizon-client#1of1", "unused", path, jobs=1, timeout=1, minutes=1)

                report = json.loads(path.read_text(encoding="utf-8"))
                self.assertEqual(result, status)
                self.assertTrue(report["complete"])
                self.assertEqual(report["ran"], [])
                self.assertEqual([entry["test"] for entry in report["gone"]], gone)
                self.assertEqual(report["skipped"], skipped)


@unittest.skipIf(os.name == "nt", "process groups and a Bash program")
class DailyEachTests(unittest.TestCase):
    def run_shard(self, rows, shard="horizon-client", **options):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder, "program")
            program.write_text(PROGRAM)
            program.chmod(program.stat().st_mode | stat.S_IXUSR)
            report = Path(folder, "out/report.json")
            output = io.StringIO()
            arguments = {"jobs": 4, "timeout": 2, "minutes": 5, **options}
            with mock.patch.object(ignored_tests, "listed_entries", return_value=rows), \
                    mock.patch.dict(os.environ, {"SHAKY": str(Path(folder, "shaky"))}), \
                    contextlib.redirect_stdout(output):
                status = daily_each.run(shard, str(program), str(report), **arguments)
            return status, json.loads(report.read_text()), output.getvalue()

    def test_a_crash_or_a_hang_costs_its_own_result_only(self):
        status, report, output = self.run_shard([row(f"a::{name}") for name in ("good", "bad", "crash", "hang")])
        self.assertEqual(status, 1)
        self.assertEqual(report["passed"], 1)
        self.assertEqual({item["test"]: (item["panic"], item["ended"]) for item in report["failed"]}, {
            "a::bad": (LOCATION, None), "a::crash": (None, "signal 6"), "a::hang": (None, "timed out")})
        self.assertTrue(report["complete"])
        # What a test prints can come from the game's files.
        self.assertNotIn("the game's own text", output + json.dumps(report))

    def test_a_noisy_success_still_counts_as_passed(self):
        status, report, _ = self.run_shard([row("a::good"), row("a::noisy")], timeout=10)
        self.assertEqual((status, report["passed"], report["failed"]), (0, 2, []))

    def test_only_a_complete_final_one_test_summary_counts(self):
        names = {"a::zero", "a::forged", "a::partial"}
        status, report, _ = self.run_shard([row(name) for name in sorted(names)])
        self.assertEqual((status, report["passed"]), (1, 0))
        self.assertEqual({entry["test"] for entry in report["failed"]}, names)

    def test_a_noisy_failure_keeps_bounded_safe_diagnostics(self):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder, "program")
            program.write_text(PROGRAM)
            program.chmod(program.stat().st_mode | stat.S_IXUSR)
            passed, ended, text = daily_each.run_one(str(program), "a::noisy_bad",
                                                     ROOT / "crates/horizon-client", 10)
        self.assertFalse(passed)
        self.assertIsNone(ended)
        self.assertEqual(len(text), daily_each.OUTPUT_BYTES)
        with contextlib.redirect_stdout(io.StringIO()) as log:
            record = daily_each.diagnose("a::noisy_bad", ended, text)
        self.assertEqual(record, {"test": "a::noisy_bad", "panic": LOCATION, "ended": None})
        self.assertNotIn("the game's own text", log.getvalue() + json.dumps(record))

    def test_a_file_one_test_leaves_is_not_there_for_the_next(self):
        for _ in range(2):
            status, report, _ = self.run_shard([row("a::leaves")])
            self.assertEqual((status, report["passed"]), (0, 1))
        self.assertFalse((ROOT / "crates/horizon-client/left").exists())

    def test_known_failures_are_judged_by_their_rows(self):
        status, report, _ = self.run_shard([row("a::good"), row("a::known_bad", None, reference="#1")])
        self.assertEqual((status, report["known"], report["failed"]), (0, 1, []))
        status, report, _ = self.run_shard([row("a::known_good", None, reference="#1"), row("a::removed")])
        self.assertEqual(status, 1)
        self.assertEqual([item["test"] for item in report["passes_now"]], ["a::known_good"])
        self.assertEqual([item["test"] for item in report["gone"]], ["a::removed"])

    def test_a_skipped_test_is_named_with_the_reason_and_red_once_it_is_gone(self):
        def guest(test):
            return row(test)._replace(reason="wasm-fixture")

        # `a::bad` would fail if it ran.
        status, report, output = self.run_shard([row("a::good"), guest("a::bad")])
        self.assertEqual((status, report["passed"], report["skipped"]), (0, 1, ["a::bad"]))
        self.assertIn("1 skipped: needs the compiled wasm fixture, no workflow builds it\n- `a::bad`\n", output)
        status, report, _ = self.run_shard([row("a::good"), guest("a::removed")])
        self.assertEqual((status, report["skipped"]), (1, []))
        self.assertEqual([item["test"] for item in report["gone"]], ["a::removed"])

    def test_a_failure_that_passes_alone_is_named_but_not_red(self):
        status, report, _ = self.run_shard([row("a::good"), row("a::shaky")])
        self.assertEqual((status, report["passed"], report["unsteady"]), (0, 2, ["a::shaky"]))

    def test_tests_left_at_the_time_limit_make_the_leg_red(self):
        status, report, _ = self.run_shard([row("a::good")], minutes=-1)
        self.assertEqual((status, report["complete"], report["not_run"]), (1, False, 1))

    def test_the_legs_split_the_library_rows_of_the_package(self):
        rows = [row("a::good"), row("a::bad"), row("a::crash"), row("a::hang"), row("b::other", package="horizon-world"),
                row("c::bin", reference="bin:x"), row("d::hand", "manual"), row("e::harness", "harness"),
                row("f::guest")._replace(reason="wasm-fixture")]
        with mock.patch.object(ignored_tests, "listed_entries", return_value=rows):
            legs = [daily_each.selection("horizon-client", number, 3)[0] for number in (1, 2, 3)]
        self.assertEqual(sorted(test for leg in legs for test in leg), ["a::bad", "a::crash", "a::good", "a::hang"])

    def test_the_summary_accepts_a_legs_own_report_only_for_all_its_rows(self):
        rows = [*(row(f"a::{name}") for name in ("good", "shaky", "a_token")), row("a::known_bad", None, reference="#1"),
                row("a::bad")._replace(reason="wasm-fixture")]
        _, report, _ = self.run_shard(rows, "horizon-client#1of1")
        with mock.patch.object(ignored_tests, "listed_entries", return_value=rows):
            expected = daily_summary.expected_legs("horizon-client", 1)
            skips = daily_summary.expected_skips("horizon-client", 1)
        self.assertFalse(daily_summary.is_red(daily_summary.collect([report], expected, skips)))
        _, report, _ = self.run_shard(rows, "horizon-client#1of1", minutes=-1)
        self.assertEqual(len(daily_summary.collect([report], expected, skips)["missing"]), 1)


if __name__ == "__main__":
    unittest.main()
