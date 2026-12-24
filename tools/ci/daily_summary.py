#!/usr/bin/env python3
"""The daily tests' one issue, "Daily tests" (.github/workflows/daily-tests.yml).

    daily_summary.py [--dry-run] --commit SHA --run-url URL --package PACKAGE --legs N REPORTS

Reads the reports the legs wrote (tools/ci/daily_each.py), one JSON file per leg somewhere below REPORTS, and keeps
one issue in step with them: opened, or opened again, when something is red; its text rewritten by every red run;
closed when every test has a result and nothing is red. Which tests those are comes from the rows of
tools/ci/ignored-tests/ in this checkout, leg by leg, not from what the legs say about themselves. A comment only
when a test fails that the issue did not name yet, so its followers hear of news, not of every night.

What it writes is test names, panic locations (`path:line:column`), policy files and numbers. A report that names a
test its leg has no row for is not used at all; any other value that hasn't its shape is left out. The issue is found by its title and its
author, the workflow's own account, so nobody else's issue of that title is ever touched.
Needs `issues: write`, and GH_TOKEN for `gh`. The exit status is 1 when anything is red or missing, after the issue
is written: a run without all its results is never a green one.
"""

import argparse
import datetime as dt
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.ci import daily_each  # noqa: E402

TITLE = "Daily tests"
AUTHOR = "github-actions[bot]"
PANIC = re.compile(r"(?:crates|launcher)/[A-Za-z0-9_./-]{1,250}\.rs:\d{1,7}:\d{1,5}")
POLICY = re.compile(r"tools/ci/ignored-tests/[A-Za-z0-9_.-]{1,120}\.txt")
SHARD = re.compile(r"[a-z0-9-]{1,60}#\d{1,3}of\d{1,3}")
ENDED = re.compile(r"timed out|signal \d{1,3}")
# A row of the issue's own table, to carry over when a test was first seen failing.
SEEN = re.compile(r"^\| `([\w:]+)` \| .* \| (\d{4}-\d\d-\d\d `[0-9a-f]{9}`) \|$", re.M | re.ASCII)
ROWS = 200  # an issue holds 65,536 characters


def shaped(shape, value):
    return value if isinstance(value, str) and shape.fullmatch(value) else None


def count(value):
    return value if isinstance(value, int) and not isinstance(value, bool) and value >= 0 else 0


def entries(report, key):
    found = report.get(key)
    return [item for item in found if isinstance(item, dict)] if isinstance(found, list) else []


def expected_legs(package, legs):
    """{shard: the names of its tests}, from the rows."""
    return {f"{package}#{number}of{legs}": set(daily_each.selection(package, number, legs)[0])
            for number in range(1, legs + 1)}


def expected_skips(package, legs):
    """{shard: {test: row}} of the tests each leg names as skipped, from the rows."""
    return {f"{package}#{number}of{legs}": daily_each.skipped(package, number, legs) for number in range(1, legs + 1)}


def names_only(report, expected, skips):
    """Whether every test the report names as red or unsteady is one of `expected`, the leg's rows; a skipped one can
    only be gone."""
    unsteady = report.get("unsteady", [])
    lists = [report.get(key, []) for key in ("failed", "passes_now", "gone")]
    if not all(isinstance(found, list) for found in [unsteady, *lists]):
        return False
    named = [item.get("test") if isinstance(item, dict) else None for found in lists[:2] for item in found] + unsteady
    gone = [item.get("test") if isinstance(item, dict) else None for item in lists[2]]
    return (all(isinstance(test, str) and test in expected for test in named)
            and all(isinstance(test, str) and (test in expected or test in skips) for test in gone))


def unaccounted(report, expected, skips):
    """What is wrong with a leg's account of its tests, or None: a result for each of `expected` and no other test, and
    each of `skips` named as skipped or gone."""
    ran, skipped = report.get("ran"), report.get("skipped")
    gone = {item["test"] for item in entries(report, "gone")}
    skipped = {test for test in skipped if isinstance(test, str)} if isinstance(skipped, list) else set()
    to_skip, gone = skips.keys() - gone, gone - skips.keys()
    ran = {test for test in ran if isinstance(test, str)} if isinstance(ran, list) else set()
    if left := len(expected - ran - gone):
        return f"{left} of {len(expected)} tests have no result"
    if other := len((ran | gone) - expected):
        return f"{other} results are of tests that aren't this job's"
    if skipped != to_skip:
        return "the tests it skipped aren't the ones to skip"
    results = count(report.get("passed")) + count(report.get("known")) + sum(
        len(entries(report, key)) for key in ("failed", "passes_now"))
    if report.get("complete") is not True or results != len(ran):
        return f"it ran {len(ran)} tests and reports {results} results"
    return None


def collect(reports, expected, skips):
    """What the run says: failing tests, rows to take off, tests that needed a second try or were skipped, and what is
    missing. `expected` is expected_legs(), `skips` is expected_skips()."""
    out = {"failed": {}, "stale": {}, "unsteady": set(), "skipped": {}, "missing": [], "passed": 0, "known": 0}
    seen = set()
    for report in reports:
        shard = shaped(SHARD, report.get("shard")) if isinstance(report, dict) else None
        if shard not in expected or shard in seen:
            out["missing"].append("a report that is not one of this run's jobs, or a second one of the same job")
            continue
        seen.add(shard)
        if not names_only(report, expected[shard], skips[shard]):
            out["missing"].append(f"`{shard}`: its report is unreadable or names a test that isn't this job's")
            continue
        if wrong := unaccounted(report, expected[shard], skips[shard]):
            out["missing"].append(f"`{shard}`: {wrong}")
        gone = {item["test"] for item in entries(report, "gone")}
        out["skipped"] |= {test: row for test, row in skips[shard].items() if test not in gone}
        for item in entries(report, "failed"):
            out["failed"][item["test"]] = (shaped(PANIC, item.get("panic")), shaped(ENDED, item.get("ended")))
        for key, what in (("passes_now", "passes now"), ("gone", "no longer exists")):
            for item in entries(report, key):
                out["stale"][item["test"]] = (what, shaped(POLICY, item.get("policy")))
        out["unsteady"] |= set(report.get("unsteady", []))
        out["passed"] += count(report.get("passed"))
        out["known"] += count(report.get("known"))
    out["missing"] += [f"`{shard}` left no report: see the run" for shard in expected if shard not in seen]
    return out


def is_red(result):
    return bool(result["failed"] or result["stale"] or result["missing"])


def body(result, commit, run_url, now, old=""):
    """The issue's text. `old` is its text so far: a test keeps the day and commit it was first seen failing."""
    first = dict(SEEN.findall(old))
    today = f"{now:%Y-%m-%d} `{commit[:9]}`"
    lines = ["🤖 Agent: written by `tools/ci/daily_summary.py` (daily-tests workflow) after every red run; it closes "
             "itself when all is green.", "",
             f"Last run: {now:%Y-%m-%d %H:%M} UTC on `{commit[:9]}`, {run_url}", "",
             f"{result['passed']} tests passed, {len(result['failed'])} failed, {result['known']} known failures."]
    if result["missing"]:
        lines += ["", "**Results incomplete:**", ""] + [f"- {text}" for text in result["missing"]]
    if result["failed"]:
        lines += ["", "**Failing:**", "", "| Test | Where | First seen |", "| --- | --- | --- |"]
        for test, (panic, ended) in sorted(result["failed"].items())[:ROWS]:
            where = ", ".join([*([f"`{panic}`"] if panic else []), *([ended] if ended else [])]) or "not reported"
            lines.append(f"| `{test}` | {where} | {first.get(test, today)} |")
        if len(result["failed"]) > ROWS:
            lines.append(f"\nand {len(result['failed']) - ROWS} more: see the run.")
    if result["stale"]:
        lines += ["", "**Rows to take off:**", ""]
        lines += [f"- `{test}` {what}" + (f": `{policy}`" if policy else "")
                  for test, (what, policy) in sorted(result["stale"].items())[:ROWS]]
    if result["unsteady"]:
        lines += ["", "**Failed once, passed on the second try** (not counted as failing):", ""]
        lines += [f"- `{test}`" for test in sorted(result["unsteady"])[:20]]
    if skipped := daily_each.skip_lines(result["skipped"]):
        lines += ["", *skipped]
    return "\n".join(lines) + "\n"


def plan(result, issue, commit, run_url, now):
    """The writes, in order: ("create", text), ("reopen",), ("edit", text), ("comment", text), ("close", text)."""
    state, old = (issue["state"], issue["body"] or "") if issue else (None, "")
    if not is_red(result):
        return [("close", f"🤖 Agent: all green on `{commit[:9]}`, {run_url}")] if state == "open" else []
    if issue is None:
        return [("create", body(result, commit, run_url, now))]
    # A closed issue's failures were all green since: its dates and names are history.
    old = old if state == "open" else ""
    actions = [("reopen",)] if state == "closed" else []
    actions.append(("edit", body(result, commit, run_url, now, old)))
    new = sorted(result["failed"].keys() - dict(SEEN.findall(old)).keys())
    if new or state == "closed":
        named = "\n".join(f"- `{test}`" for test in new[:20]) + (f"\n- and {len(new) - 20} more" if len(new) > 20 else "")
        actions.append(("comment", f"🤖 Agent: red on `{commit[:9]}`, {run_url}\n\n"
                        + (f"New since the last run:\n\n{named}\n" if new else "See the text above.\n")))
    return actions


def gh(method, path, body=None):
    command = ["gh", "api", "-X", method, path, *(["--input", "-"] if body is not None else [])]
    done = subprocess.run(command, input=json.dumps(body) if body is not None else None, capture_output=True, text=True)
    if done.returncode:
        sys.exit(f"::error::GitHub refused {method} {path}: nothing more is written")
    return json.loads(done.stdout) if done.stdout.strip() else None


def find_issue(call, repo):
    """This workflow's issue: the open one, else the newest closed one, else None."""
    found = []
    for page in range(1, 11):
        batch = call("GET", f"repos/{repo}/issues?creator={AUTHOR.replace('[', '%5B').replace(']', '%5D')}"
                            f"&state=all&per_page=100&page={page}")
        found += [issue for issue in batch if issue["title"] == TITLE and "pull_request" not in issue]
        if len(batch) < 100:
            break
    return max(found, key=lambda issue: (issue["state"] == "open", issue["number"]), default=None)


def apply(actions, issue, repo, call):
    where = f"repos/{repo}/issues" + (f"/{issue['number']}" if issue else "")
    for action, *text in actions:
        if action == "create":
            call("POST", where, {"title": TITLE, "body": text[0], "labels": ["bug"]})
        elif action == "reopen":
            call("PATCH", where, {"state": "open"})
        elif action == "edit":
            call("PATCH", where, {"body": text[0]})
        else:
            call("POST", f"{where}/comments", {"body": text[0]})
            if action == "close":
                call("PATCH", where, {"state": "closed", "state_reason": "completed"})


def read(folder):
    reports = []
    for path in sorted(Path(folder).rglob("*.json")):
        try:
            reports.append(json.loads(path.read_text(encoding="utf-8")))
        except (OSError, ValueError):
            reports.append(None)  # counted as no job's report: red
    return reports


def main(arguments=None, call=gh):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("reports")
    parser.add_argument("--commit", required=True)
    parser.add_argument("--run-url", required=True)
    parser.add_argument("--package", required=True)
    parser.add_argument("--legs", type=int, required=True)
    parser.add_argument("--repo", default="horizon-rust/horizon")
    parser.add_argument("--dry-run", action="store_true", help="print what it would write, change nothing")
    args = parser.parse_args(arguments)
    expected = expected_legs(args.package, args.legs)
    if not all(expected.values()):
        sys.exit(f"::error::{args.package} has no daily tests for some of {args.legs} jobs")
    result = collect(read(args.reports), expected, expected_skips(args.package, args.legs))
    issue = find_issue(call, args.repo)
    actions = plan(result, issue, args.commit, args.run_url, dt.datetime.now(dt.timezone.utc))
    for action, *text in actions:
        print(f"== {action}", *text, sep="\n")
    if not args.dry_run:
        apply(actions, issue, args.repo, call)
    print(f"daily tests: {'red' if is_red(result) else 'green'}, {result['passed']} passed")
    print("", *daily_each.skip_lines(result["skipped"]), "", sep="\n")
    for text in result["missing"]:
        print(f"::error::results incomplete: {text}")
    return 1 if is_red(result) else 0


if __name__ == "__main__":
    sys.exit(main())
