#!/usr/bin/env python3
"""Compare Tab-bound drops, hotbar swaps and keyboard focus against the pinned survival inventory."""
import argparse
import os
from pathlib import Path
import tempfile

try:
    from . import integration_env, lab, oracle_harness as harness, test_rust_parity as base
except ImportError:
    import integration_env, lab, oracle_harness as harness, test_rust_parity as base


DROP = 'game::pad_menu::tab_drop_tests::tab_bound_to_drop_keeps_the_hovered_slot_while_focus_moves'
HOTBAR = 'game::pad_menu::tab_drop_tests::tab_bound_to_hotbar_swaps_the_hovered_slot_while_focus_moves'
CASES = (
    ('drop', DROP, 'HORIZON_TAB_DROP_OUTPUT', 2, 'drops'),
    ('hotbar', HOTBAR, 'HORIZON_TAB_HOTBAR_OUTPUT', 1, 'hotbar swaps'),
)


def run_case(build, classes, dependencies, fixture, case):
    mode, test, output_var, expected_lines, description = case
    suffix = '' if mode == 'drop' else '-hotbar'
    client_out, rust_out = build / f'client{suffix}.txt', build / f'rust{suffix}.txt'
    for output in (client_out, rust_out):
        output.unlink(missing_ok=True)
    harness.java_run(build, classes, dependencies, 'VanillaTabDropOracle',
                     [client_out, mode], f'client{suffix}')

    with tempfile.TemporaryDirectory(prefix=f'horizon-tab-{mode}-') as scratch:
        env = integration_env.game_environment(os.environ, scratch)
        env.setdefault('HORIZON_TEST_RESOURCES', str(lab.RESOURCES))
        # Do not inherit a sibling test's output or its fresh-child marker.
        for key in ('HORIZON_TAB_DROP_OUTPUT', 'HORIZON_TAB_HOTBAR_OUTPUT',
                    'HORIZON_TAB_DROP_CHILD', 'HORIZON_TAB_HOTBAR_CHILD'):
            env.pop(key, None)
        env[output_var] = str(rust_out)
        flags = [test, '--exact', '--ignored', '--nocapture']
        command = (
            [fixture.resolve(), *flags] if fixture else
            ['cargo', 'test', '--locked', '-p', 'horizon-client', '--lib', '--', *flags]
        )
        with integration_env.suite_lock():
            harness.run_logged(command, build, f'rust{suffix}', env=env, timeout=3600)
    matched = harness.compare(client_out, rust_out, expected_lines)
    print(f'{matched} Tab-bound {description} match the pinned client')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--fixture', type=Path, help='An already-built Horizon client lib test executable')
    args = parser.parse_args()
    lock, jars, _ = base.verify_artifacts()
    build = lab.LOCAL / 'rust-tab-drop-parity'
    build.mkdir(parents=True, exist_ok=True)
    classes, dependencies, _ = harness.compile_oracle(
        build, 'VanillaTabDropOracle', jars, harness.baking.client_libraries(), lock['minecraft']['java_major'])
    for case in CASES:
        run_case(build, classes, dependencies, args.fixture, case)


if __name__ == '__main__':
    main()
