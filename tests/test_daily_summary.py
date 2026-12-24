"""The daily tests' one issue: what opens, changes and closes it, and what may stand in it."""
import contextlib
import datetime as dt
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tools.ci import daily_each, daily_summary as summary, ignored_tests

COMMIT, NEXT = "a" * 40, "b" * 40
RUN = "https://github.com/horizon-rust/horizon/actions/runs/1"
DAY = dt.datetime(2026, 12, 24, 4, 30, tzinfo=dt.timezone.utc)
PANIC = "crates/horizon-client/src/game/mobs/fangs.rs:7:3"


def failure(test, panic=PANIC, ended=None):
    return {"test": test, "panic": panic, "ended": ended}


EXPECTED = {"horizon-client#1of2": {"a::b", "a::c", "a::d"}, "horizon-client#2of2": {"b::a", "b::b"}}
GUEST = ignored_tests.Row("horizon-client", "a::guest", "lib", "daily", "tools/ci/ignored-tests/topic.txt")._replace(
    reason="wasm-fixture")
SKIPS = {"horizon-client#1of2": {"a::guest": GUEST}, "horizon-client#2of2": {}}


def leg(number, count=2, **fields):
    """A leg's report: every test of the leg ran, those not in `fields` passed."""
    tests = sorted(EXPECTED.get(f"horizon-client#{number}of{count}", {"x::y"}))
    red = len(fields.get("failed", [])) + len(fields.get("passes_now", []))
    gone = [item["test"] for item in fields.get("gone", [])]
    ran = [test for test in tests if test not in gone]
    return {"shard": f"horizon-client#{number}of{count}", "tests": len(tests), "complete": True, "failed": [],
            "passes_now": [], "gone": [], "not_run": 0, "known": 0, "passed": len(ran) - red, "ran": ran,
            "unsteady": [], "skipped": ["a::guest"] if number == 1 and "a::guest" not in gone else [], **fields}


def result(*reports):
    return summary.collect(list(reports), EXPECTED, SKIPS)


def issue(text, state="open"):
    return {"number": 7, "state": state, "body": text}


class CollectTests(unittest.TestCase):
    def test_green_needs_every_leg_to_its_end(self):
        self.assertFalse(summary.is_red(result(leg(1), leg(2))))
        self.assertTrue(summary.is_red(result(leg(1))))
        self.assertTrue(summary.is_red(result()))
        # The report a leg writes before its first test.
        started = result(leg(1), {"shard": "horizon-client#2of2", "tests": 10, "complete": False})
        self.assertEqual(started["missing"], ["`horizon-client#2of2`: 2 of 2 tests have no result"])

    def test_only_this_runs_legs_with_every_test_by_name_count(self):
        for what, reports in {
            "another split's leg": [leg(1), leg(2, count=3)],
            "a leg too many": [leg(1), leg(2), leg(3, count=3)],
            "one leg twice": [leg(1), leg(1)],
            "a second report of a leg": [leg(1), leg(2), leg(2)],
            "a test left out, `complete` all the same": [leg(1, ran=["a::b", "a::c"], tests=2, passed=2), leg(2)],
            "another test in its place": [leg(1, ran=["a::b", "a::c", "a::x"]), leg(2)],
            "a test too many": [leg(1, ran=["a::b", "a::c", "a::d", "a::x"], passed=4), leg(2)],
            "no names": [leg(1, ran=None), leg(2)],
            "a result that is neither passed nor red": [leg(1, passed=2), leg(2)],
            "a skipped test it doesn't name": [leg(1, skipped=[]), leg(2)],
            "a test skipped that has to run": [leg(1), leg(2, skipped=["b::a"])],
            "a leg that says it is not complete": [leg(1), leg(2, complete=False)],
            "a file that is no report": [leg(1), leg(2), None],
        }.items():
            with self.subTest(what):
                self.assertTrue(result(*reports)["missing"])
                [(action, text)] = summary.plan(result(*reports), None, COMMIT, RUN, DAY)
                self.assertEqual(action, "create")
                self.assertIn("**Results incomplete:**", text)

    def test_the_expected_tests_are_the_rows(self):
        rows = {row.test for row in ignored_tests.daily_rows()
                if row.package == "horizon-client" and row.reference == "lib"
                and row.reason not in daily_each.SKIPPED}
        legs = summary.expected_legs("horizon-client", 8)
        skips = {test: row for leg in summary.expected_skips("horizon-client", 8).values() for test, row in leg.items()}
        # A reason no row has any more goes from SKIPPED.
        self.assertEqual({row.reason for row in skips.values()}, set(daily_each.SKIPPED))
        self.assertFalse(skips.keys() & set().union(*legs.values()))
        self.assertEqual(sorted(legs), [f"horizon-client#{number}of8" for number in range(1, 9)])
        self.assertLessEqual(rows, set().union(*legs.values()))
        self.assertEqual(sum(map(len, legs.values())), len(set().union(*legs.values())))

    def test_skipped_tests_are_named_with_the_reason_and_a_removed_one_is_red(self):
        green = result(leg(1), leg(2))
        self.assertFalse(summary.is_red(green))
        self.assertIn("1 skipped: needs the compiled wasm fixture, no workflow builds it\n- `a::guest`\n",
                      summary.body(green, COMMIT, RUN, DAY))
        removed = result(leg(1, gone=[{"test": "a::guest", "policy": GUEST.file}]), leg(2))
        self.assertEqual((removed["stale"], removed["missing"]), ({"a::guest": ("no longer exists", GUEST.file)}, []))
        self.assertNotIn("skipped", summary.body(removed, COMMIT, RUN, DAY))

    def test_only_names_locations_and_numbers_reach_the_issue(self):
        bad = "the game's | own text\n@someone"
        found = result(leg(1, failed=[failure("a::b", panic=bad, ended=bad)], passed=bad,
                           gone=[{"test": "a::c", "policy": bad}]), leg(2), {"shard": bad}, [bad])
        text = summary.body(found, COMMIT, RUN, DAY)
        self.assertNotIn("own text", text)
        self.assertNotIn("@someone", text)
        self.assertIn("| `a::b` | not reported |", text)

    def test_a_report_naming_a_test_that_is_not_its_legs_is_not_used(self):
        # `b::a` is a row, but the other leg's; `a::secret` has a test name's shape and no row.
        for name in ("a::secret", "b::a", None, ["a::b"]):
            for lists in ({"failed": [failure("a::b"), failure(name)]}, {"passes_now": [{"test": name}]},
                          {"gone": [{"test": name}]}, {"unsteady": [name]}):
                with self.subTest(name=name, lists=lists):
                    found = result(leg(1, **lists), leg(2))
                    self.assertEqual((found["failed"], found["stale"], found["unsteady"]), ({}, {}, set()))
                    self.assertEqual(len(found["missing"]), 1)
                    self.assertNotIn("a::secret", summary.body(found, COMMIT, RUN, DAY))


class PlanTests(unittest.TestCase):
    def plan(self, found, old, commit=NEXT):
        return summary.plan(found, old, commit, RUN, DAY + dt.timedelta(days=1))

    def test_nothing_is_written_while_all_is_green(self):
        self.assertEqual(self.plan(result(leg(1), leg(2)), None), [])
        self.assertEqual(self.plan(result(leg(1), leg(2)), issue("", "closed")), [])

    def test_the_same_red_changes_the_text_but_adds_no_comment(self):
        found = result(leg(1, failed=[failure("a::b")]), leg(2))
        [(action, text)] = self.plan(found, None, COMMIT)
        self.assertEqual(action, "create")
        self.assertTrue(text.startswith("🤖 Agent: "))
        [(action, later)] = self.plan(found, issue(text))
        self.assertEqual(action, "edit")
        # First seen stays the first run's day and commit.
        first = f"| `a::b` | `{PANIC}` | 2026-12-25 `{'a' * 9}` |"
        self.assertIn(first, text)
        self.assertIn(first, later)
        self.assertIn(f"on `{'b' * 9}`", later)

    def test_a_new_failure_is_a_comment_naming_only_it(self):
        text = summary.body(result(leg(1, failed=[failure("a::b")]), leg(2)), COMMIT, RUN, DAY)
        found = result(leg(1, failed=[failure("a::b"), failure("a::c", None, "timed out")]), leg(2))
        edit, comment = self.plan(found, issue(text))
        self.assertIn("| `a::c` | timed out |", edit[1])
        self.assertEqual(comment[0], "comment")
        self.assertIn("`a::c`", comment[1])
        self.assertNotIn("`a::b`", comment[1])

    def test_green_closes_it_and_the_next_red_opens_the_same_one_again(self):
        red = result(leg(1, failed=[failure("a::b")]), leg(2))
        text = summary.body(red, COMMIT, RUN, DAY)
        self.assertEqual([action for action, _ in self.plan(result(leg(1), leg(2)), issue(text))], ["close"])
        actions = self.plan(red, issue(text, "closed"))
        self.assertEqual([action[0] for action in actions], ["reopen", "edit", "comment"])
        self.assertIn(f"2026-12-25 `{'b' * 9}`", actions[1][1])


class MainTests(unittest.TestCase):
    def run_main(self, issues, reports, *options):
        writes = []
        self.status = None

        def call(method, path, body=None):
            if method == "GET":
                self.assertIn("creator=github-actions%5Bbot%5D", path)
                return issues
            writes.append((method, path, body))
            return None

        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()):
            for number, report in enumerate(reports):
                Path(folder, f"r{number}").mkdir()
                Path(folder, f"r{number}", "report.json").write_text(json.dumps(report))
            with mock.patch.object(summary, "expected_legs", return_value=EXPECTED), \
                    mock.patch.object(summary, "expected_skips", return_value=SKIPS):
                self.status = summary.main([folder, "--commit", COMMIT, "--run-url", RUN, "--package", "horizon-client",
                                            "--legs", "2", *options], call)
        return writes

    def test_only_the_issue_of_this_title_is_written(self):
        issues = [{"number": 9, "title": "Daily tests of something", "state": "open", "body": ""},
                  {"number": 8, "title": "Daily tests", "state": "closed", "body": ""},
                  {"number": 7, "title": "Daily tests", "state": "open", "body": ""}]
        writes = self.run_main(issues, [leg(1, failed=[failure("a::b")]), leg(2)])
        self.assertEqual({path for _, path, _ in writes},
                         {"repos/horizon-rust/horizon/issues/7", "repos/horizon-rust/horizon/issues/7/comments"})
        self.assertEqual(self.run_main(issues, [], "--dry-run"), [])

    def test_missing_reports_fail_the_job_and_leave_the_issue_open(self):
        issues = [{"number": 7, "title": "Daily tests", "state": "open", "body": ""}]
        for reports in ([], [leg(1)]):
            [(method, _, written)] = self.run_main(issues, reports)
            self.assertEqual((self.status, method), (1, "PATCH"))
            self.assertNotIn("state", written)
            self.assertIn("**Results incomplete:**", written["body"])
        writes = self.run_main(issues, [leg(1), leg(2)])
        self.assertEqual(self.status, 0)
        self.assertEqual(writes[-1][2]["state"], "closed")


if __name__ == "__main__":
    unittest.main()
