"""`armor stand dismount`: where a vehicle lets an armor stand off (#28273)."""

GROUP = 'armor stand dismount'


def cases(cmd, setup):
    """`LivingEntity.dismountVehicle` for an armor stand: beside a minecart, a pig, a horse or a boat, on top of a
    vehicle with no search of its own, and at the nearest free position off a vehicle that is removed."""
    stand, vehicle = '@e[tag=sd_s,limit=1]', '@e[tag=sd_v,limit=1]'
    rider = '@e[tag=sd_r,limit=1]'
    ops = setup('/fill 0 219 12 16 226 28 minecraft:air', '/fill 0 219 12 16 219 28 minecraft:stone')
    still = 'NoAI:1b,Silent:1b,PersistenceRequired:1b,'
    clear = [*setup('/kill @e[tag=sd_r]', '/kill @e[tag=sd_s]', '/kill @e[tag=sd_v]', '/kill @e[type=item]'),
             {'op': 'tick', 'n': 25}]

    def where(of=stand):
        return cmd(f'/data get entity {of} Pos')

    def mounted(kind, nbt='', stand_nbt='', at='8.5 220 20.5'):
        return [*setup(f'/summon {kind} {at} {{{nbt}Tags:["sd_v"]}}',
                       f'/summon armor_stand 4.5 220 20.5 {{{stand_nbt}Tags:["sd_s"]}}'),
                cmd(f'/ride {stand} mount {vehicle}')]

    seats = (('minecart', ''), ('oak_boat', ''), ('pig', still), ('horse', still), ('zombie', still),
             ('armor_stand', ''), ('interaction', ''), ('tnt', 'fuse:10000s,'))
    for size in ('', 'Small:1b,'):
        for kind, nbt in seats:
            for leave in (f'/ride {stand} dismount', f'/kill {vehicle}'):
                # A hurt horse rears by chance, and that moves the seat.
                if leave.startswith('/kill') and (size or kind == 'horse'):
                    continue
                ops += [*mounted(kind, nbt, size), {'op': 'tick', 'n': 3}, cmd(leave), where(),
                        {'op': 'tick', 'n': 60}, where(), *clear]
    # A block in the stand's place when the vehicle goes: the free position is another one.
    for kind, y in (('oak_boat', 222), ('minecart', 222), ('armor_stand', 223), ('interaction', 222)):
        ops += [*mounted(kind), {'op': 'tick', 'n': 3}, *setup(f'/setblock 8 {y} 20 minecraft:stone'),
                cmd(f'/kill {vehicle}'), where(), *setup(f'/setblock 8 {y} 20 minecraft:air'), *clear]
    # What rides the stand goes with it at once, off a live vehicle and off a removed one.
    for leave in (f'/ride {stand} dismount', f'/kill {vehicle}', f'/kill {stand}'):
        ops += [*mounted('oak_boat'), *setup(f'/summon pig 6.5 220 20.5 {{{still}Tags:["sd_r"]}}'),
                cmd(f'/ride {rider} mount {stand}'), {'op': 'tick', 'n': 3}, cmd(leave), where(rider), *clear]
    # A powered activator rail throws it out inside the minecart's own tick.
    ops += setup('/setblock 8 219 20 minecraft:redstone_block', '/setblock 8 220 20 minecraft:activator_rail')
    ops += [*mounted('minecart', at='8.5 220.0625 20.5'), {'op': 'tick', 'n': 1}, where(), {'op': 'tick', 'n': 20},
            where(), *clear]
    ops += setup('/setblock 8 220 20 minecraft:air', '/setblock 8 219 20 minecraft:stone')
    # A downward bubble column empties a boat.
    ops += setup('/fill 5 220 17 11 221 23 minecraft:stone', '/fill 6 219 18 10 219 22 minecraft:magma_block',
                 '/fill 6 220 18 10 221 22 minecraft:water')
    ops += [{'op': 'tick', 'n': 40}, *mounted('oak_boat', at='8.5 222 20.5')]
    for _ in range(10):
        ops += [{'op': 'tick', 'n': 10}, cmd(f'/execute as {stand} on vehicle if entity @s[type=oak_boat]')]
    ops += clear
    return ops + setup('/fill 0 219 12 16 226 28 minecraft:air')
