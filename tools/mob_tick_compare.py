#!/usr/bin/env python3
"""Print per-phase median deltas between two mob_tick_bench JSON reports.

Usage: python3 tools/mob_tick_compare.py BASE.json BRANCH.json
Positive % means the branch is slower. Reports come from the
`mob_tick_bench` example (see docs/benchmark.md); the measured workload
must match, but the number of repeats may differ.
"""

import json
import sys


WORKLOAD_FIELDS = (
    "benchmark", "seed", "mobs", "ticks_per_repeat", "warmup_ticks",
    "spawning", "idle_percent",
)
MISSING = object()


def main():
    if len(sys.argv) != 3:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    reports = []
    for path in sys.argv[1:]:
        with open(path, encoding="utf-8") as f:
            report = json.load(f)
        if report.get("deterministic") is False:
            print(f"{path}: benchmark repeats diverged", file=sys.stderr)
            return 2
        reports.append(report)
    base_report, branch_report = reports
    for field in WORKLOAD_FIELDS:
        # The original producer did not emit idle_percent: all fixture mobs
        # ticked, equivalent to --idle 0. Both absent preserves minimal legacy
        # reports; otherwise a missing input cannot establish equal workloads.
        default = 0 if field == "idle_percent" else MISSING
        b = base_report.get(field, default)
        c = branch_report.get(field, default)
        if b == c:
            continue
        if b is MISSING or c is MISSING:
            path = sys.argv[1] if b is MISSING else sys.argv[2]
            print(f"{path}: missing workload field {field}; cannot compare", file=sys.stderr)
        else:
            print(f"workload mismatch for {field}: {sys.argv[1]}={b!r}, {sys.argv[2]}={c!r}",
                  file=sys.stderr)
        return 2
    base, branch = base_report["phases"], branch_report["phases"]
    print(f"{'phase':<28} {'base ns/tick':>14} {'branch ns/tick':>14} {'delta':>9}")
    for name in sorted(set(base) | set(branch), key=lambda n: -(branch.get(n, {}).get("median_ns_per_tick", 0.0))):
        b = base.get(name, {}).get("median_ns_per_tick")
        c = branch.get(name, {}).get("median_ns_per_tick")
        if b is None or c is None:
            print(f"{name:<28} {b if b is not None else '-':>14} {c if c is not None else '-':>14} {'-':>9}")
            continue
        if b == 0:
            delta = "new" if c else "+0.00%"
        else:
            delta = f"{(c - b) / b * 100.0:+.2f}%"
        print(f"{name:<28} {b:>14,.0f} {c:>14,.0f} {delta:>9}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
