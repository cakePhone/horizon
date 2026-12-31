#!/usr/bin/env python3
"""Check vanilla's portal calculator and Horizon's actual arrival/explosion paths.

The Java side calls the actual pinned calculator without creating a server. Rust
runs portal and explicit-teleport item merging, TNT's transient portal state and
blasts, plus the sulfur-cube regression. This is scoped contract coverage, not a
full cross-dimension vanilla server transcript.
"""

try:
    from .portal_blast_harness import run_harness
except ImportError:
    from portal_blast_harness import run_harness


def main(rust_filters=("portal_blast_sulfur_cube_", "portal_arrival_effects_"), rust_tests=8):
    run_harness("sulfur-portal-blast-parity", __file__, "VanillaSulfurPortalBlastOracle",
                [*rust_filters, "--include-ignored", "--color", "never", "--test-threads", "1"],
                rust_tests, __doc__, "Portal arrivals/blasts")


if __name__ == "__main__":
    main()
