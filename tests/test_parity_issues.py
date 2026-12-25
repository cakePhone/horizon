import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

from tools.ci import parity_issues as issues


class ParityIssuesTests(unittest.TestCase):
    def test_results_merge_shards_and_skip_earlier_runs(self):
        state = {"harnesses": {
            "food": {"status": "pass", "finished": "2026-10-15T03:10:00"},
            "datafix#1": {"status": "pass", "finished": "2026-10-15T03:20:00"},
            "datafix#2": {"status": "fail", "finished": "2026-10-15T03:21:00"},
            "light": {"status": "fail", "finished": "2026-10-14T03:30:00"},
            "copied": {"status": "pass", "finished": "2026-10-15T03:30:00", "shared": True},
        }}
        entries = ["food", "datafix#1", "datafix#2", "light", "copied"]
        self.assertEqual(issues.results(state, "2026-10-15T03:00:00", entries), {"food": "pass", "datafix": "fail"})

    def test_a_partial_pass_cannot_close_a_sharded_harness_issue(self):
        state = {"harnesses": {
            "datafix#1": {"status": "pass", "finished": "2026-10-15T03:20:00"},
            "datafix#2": {"status": "fail", "finished": "2026-10-14T03:20:00"},
        }}
        entries = ["datafix#1", "datafix#2"]
        since = "2026-10-15T03:00:00"
        previous, open_issues = {"datafix": "fail"}, {"datafix": 16500}
        self.assertEqual(issues.plan(issues.results(state, since, entries), previous, open_issues), [])

        state["harnesses"]["datafix#2"] = {"status": "pass", "finished": "2026-10-15T03:21:00"}
        self.assertEqual(issues.plan(issues.results(state, since, entries), previous, open_issues),
                         [("close", "datafix")])

    def test_plan_opens_comments_and_closes(self):
        now = {"a": "fail", "b": "fail", "c": "pass", "d": "fail", "e": "pass"}
        previous = {"a": "pass", "b": "fail", "c": "fail", "e": "pass"}
        # A harness no audit ran before (d) gets an issue as one that passed does (a): #15158's nine merged failing
        # and no audit reported them. One that keeps passing (e) gets nothing.
        self.assertEqual(issues.plan(now, previous, {"b": 7, "c": 8}),
                         [("open", "a"), ("comment", "b"), ("close", "c"), ("open", "d")])
        # The first audit only records: it compares the results with themselves.
        self.assertEqual(issues.plan(now, now, {}), [])

    def test_many_new_failures_at_once_are_one_report(self):
        many = [("open", f"h{i}") for i in range(issues.MASS_FAILURE + 1)]
        self.assertEqual(issues.mass_failure(many + [("comment", "x"), ("close", "y")]),
                         [f"h{i}" for i in range(issues.MASS_FAILURE + 1)])
        # A few real regressions still get one issue each.
        self.assertEqual(issues.mass_failure([("open", "a"), ("open", "b"), ("comment", "c")]), [])

    def test_a_lasting_mass_failure_goes_on_the_open_report(self):
        listed = [{"number": 17794, "title": "Nightly audit: 57 harnesses newly fail"},
                  {"number": 16300, "title": "Parity regression: boat_void"},
                  {"number": 17343, "title": "Nightly audit: 58 harnesses newly fail"}]
        self.assertEqual(issues.mass_issue(listed), 17343)
        self.assertIsNone(issues.mass_issue(listed[1:2]))

    def test_no_mass_failure_closes_every_open_mass_issue(self):
        listed = [{"number": 5, "title": "Parity regression: x"},
                  {"number": 9, "title": "Nightly audit: 21 harnesses newly fail"},
                  {"number": 12, "title": "Nightly audit: 57 harnesses newly fail"}]
        # Two duplicates can be open at once (#17343/#17794): both close, not just the lowest-numbered one.
        self.assertEqual(issues.mass_issues(listed), [9, 12])
        calls = []

        def call(*arguments, dry_run=False):
            calls.append(arguments)

        self.assertEqual(issues.close_mass_issues(listed, "c" * 40, "run", call=call), [9, 12])
        self.assertEqual([c[0:2] for c in calls], [("issue", "close"), ("issue", "close")])
        self.assertEqual([c[2] for c in calls], ["9", "12"])
        self.assertIn("No mass failure", calls[0][4])
        # No open mass issue: nothing is closed.
        calls.clear()
        self.assertEqual(issues.close_mass_issues(listed[:1], "c" * 40, "run", call=call), [])
        self.assertEqual(calls, [])

    def test_mass_issues_close_only_after_a_finished_audit_with_history(self):
        self.assertFalse(issues.should_close_mass(None, True))
        self.assertFalse(issues.should_close_mass({"a": "fail"}, False))
        self.assertTrue(issues.should_close_mass({"a": "fail"}, True))


    def test_log_tail_matches_exact_harness_and_its_shards_and_retries(self):
        with tempfile.TemporaryDirectory() as folder:
            logs = Path(folder)
            for name in ("datafix.log", "datafix.first-run.log", "datafix#1.log",
                         "datafix#1.first-run.log", "datafix#2.log", "datafix_catalog.log",
                         "datafix#wrong.log", "datafix#1.extra.log", "datafix#0.log", "datafix#01.log"):
                (logs / name).write_text(name + "\n")
            with mock.patch.object(issues, "LOGS", logs):
                self.assertEqual(issues.log_tail("datafix").splitlines(), [
                    "datafix#1.first-run.log", "", "datafix#1.log", "", "datafix#2.log", "",
                    "datafix.first-run.log", "", "datafix.log"])
                self.assertEqual(issues.log_tail("does_not_exist"), "")
                # Names are literal, not a glob or regex expression.
                (logs / "fixture[1].log").write_text("exact")
                (logs / "fixture1.log").write_text("other")
                self.assertEqual(issues.log_tail("fixture[1]"), "exact")

    def test_nightly_issue_does_not_replace_failure_with_another_harness_log(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            logs = root / "logs"
            logs.mkdir()
            (logs / "food.log").write_text("actual failure\n")
            (logs / "food.first-run.log").write_text("first failure\n")
            (logs / "food_properties.log").write_text("unrelated pass\n" * 100)
            state, audit = root / "state.json", root / "audit.json"
            since = "2026-10-15T03:00:00"
            state.write_text(json.dumps({"harnesses": {
                "food": {"status": "fail", "finished": since},
                "food_properties": {"status": "pass", "finished": since},
            }}))
            audit.write_text(json.dumps({"food": "pass", "food_properties": "pass"}))
            for listed, action in (([], "create"), ([{"number": 7, "title": "Parity regression: food"}], "comment")):
                with self.subTest(action=action), mock.patch.object(issues, "LOGS", logs), \
                        mock.patch.object(issues, "STATE", state), mock.patch.object(issues, "AUDIT", audit), \
                        mock.patch.object(issues.parity, "harnesses", return_value=["food", "food_properties"]), \
                        mock.patch.object(issues, "gh", side_effect=[json.dumps(listed), ""]) as gh, \
                        mock.patch.object(sys, "argv", ["parity_issues.py", "--since", since, "--complete", "--dry-run"]), \
                        contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(issues.main(), 0)
                    calls = [call for call in gh.call_args_list if call.args[:2] == ("issue", action)]
                    self.assertEqual(len(calls), 1)
                    body = calls[0].args[calls[0].args.index("--body") + 1]
                    self.assertIn("actual failure", body)
                    self.assertIn("first failure", body)
                    self.assertNotIn("unrelated pass", body)
                    self.assertTrue(calls[0].kwargs["dry_run"])


if __name__ == "__main__":
    unittest.main()
