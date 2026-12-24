"""Read the exact position before a dispensed projectile's first tick."""

GROUP = 'projectile dispenser launch position'


def cases(cmd, setup):
    x, y, z = 6743, 300, 6739
    ops = [*setup(f'/forceload add {x} {z}'),
           {'op': 'wait_chunks', 'chunks': [[x >> 4, z >> 4]]}]
    for kind, facing in [('snowball', 'down'), ('splash_potion', 'east')]:
        pos = f'{x} {y} {z}'
        nearby = f'@e[type=minecraft:{kind},x={x},y={y},z={z},distance=..3'
        ops += [*setup(f'/setblock {pos} dispenser[facing={facing}]'
                       f'{{Items:[{{Slot:0b,id:"minecraft:{kind}",count:1}}]}}'),
                {'op': 'crafter_tick', 'pos': [x, y, z]},
                cmd(f'/data get entity {nearby},limit=1] Pos', expect_result=3),
                *setup(f'/kill {nearby}]', f'/setblock {pos} air')]
    return [*ops, *setup(f'/forceload remove {x} {z}')]
