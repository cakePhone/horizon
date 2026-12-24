"""A distant forced chunk is entity-ticking immediately after the harness wait."""

GROUP = 'wait chunks publishes ticket state'


def cases(cmd, setup):
    x, z = 7216, 7376
    at = f'{x + 8} 300 {z + 8}'
    check = f'/execute if loaded {at}'
    return [*setup(f'/forceload add {x} {z}'),
            {'op': 'wait_chunks', 'chunks': [[x >> 4, z >> 4]]},
            cmd(check, expect_result=1),
            cmd(f'/setblock {at} glass', expect_result=1),
            cmd(check, expect_result=1),
            {'op': 'tick', 'n': 1},
            cmd(check, expect_result=1),
            *setup(f'/setblock {at} air', f'/forceload remove {x} {z}')]
