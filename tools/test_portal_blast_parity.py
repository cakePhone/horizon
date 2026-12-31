#!/usr/bin/env python3
"""Check vanilla's portal calculator and Horizon's isolated TNT blast regressions.

The Java side calls the actual pinned calculator without creating a server. Rust
runs the production teleport, persistence, mob-event and explosion paths. This is
scoped contract coverage, not a full cross-dimension vanilla server transcript.
"""

try:
    from .portal_blast_harness import run_harness
except ImportError:
    from portal_blast_harness import run_harness


def main(rust_filter="portal_blast_", rust_tests=3):
    run_harness("portal-blast-parity", __file__, "VanillaPortalBlastOracle",
                [rust_filter, "--include-ignored", "--color", "never"],
                rust_tests, __doc__, "Portal blast")


if __name__ == "__main__":
    main()
