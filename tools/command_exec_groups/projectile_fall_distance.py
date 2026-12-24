"""Read projectile fall distance after its own movement and block effects."""

GROUP = 'projectile movement fall distance'


def cases(cmd, setup):
    x, y, z = 6913, 280, 6913
    target = '@e[tag=fall_probe,limit=1]'
    ops = [*setup(f'/forceload add {x} {z}'),
           {'op': 'wait_chunks', 'chunks': [[x >> 4, z >> 4]]}]

    def observe(kind, z_offset, motion, extra=''):
        return [*setup(f'/summon minecraft:{kind} {x + 0.5} {y + 0.5} {z + z_offset + 0.5} '
                       f'{{Tags:["fall_probe"],NoGravity:1b,fall_distance:4.0d,Motion:{motion}{extra}}}'),
                {'op': 'tick', 'n': 1},
                cmd(f'/data get entity {target} fall_distance'),
                {'op': 'tick', 'n': 1},
                cmd(f'/data get entity {target} fall_distance'),
                *setup(f'/kill {target}')]

    ops += observe('snowball', 0, '[0d,-0.5d,0d]')
    ops += observe('snowball', 1, '[0d,0.5d,0d]')
    ops += [*setup(f'/setblock {x + 2} {y} {z + 2} water'),
            *observe('snowball', 2, '[4.0d,0d,0d]'),
            *setup(f'/setblock {x + 2} {y} {z + 2} air')]
    ops += [*setup(f'/setblock {x} {y} {z + 3} lava'),
            *observe('snowball', 3, '[0d,0d,0d]'),
            *setup(f'/setblock {x} {y} {z + 3} air')]
    ops += observe('wind_charge', 4, '[0d,-0.5d,0d]')
    ops += observe('snowball', 5, '[0d,0d,0d]', ',OnGround:1b')
    ops += observe('experience_bottle', 6, '[0d,-0.5d,0d]')
    ops += observe('trident', 7, '[0d,-0.5d,0d]')
    return [*ops, *setup(f'/forceload remove {x} {z}')]
