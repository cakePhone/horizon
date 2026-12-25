"""`entity use on cooldown`: a click on a mob with an item on cooldown doesn't reach the mob (#28498)."""

GROUP = 'entity use on cooldown'
TAG = 28498  # UUIDs of entity_use_on_cooldown's cows


def cases(cmd, setup):
    """`Player.interactOn` passes before `Entity.interact` while the hand's item is on cooldown, so a cow isn't fed.
    A thrown snowball starts the cooldown of its `cooldown_group`. Wheat of that group feeds nothing: the stack
    keeps its count and the cow isn't in love. Wheat of another group then feeds the same cow."""
    x0, y0, z0 = 9248, 250, 3104
    cow = f'{TAG:08x}-0000-0000-0000-000000000001'

    def held(item, group, count):
        return (f'/item replace entity @s weapon.mainhand with minecraft:{item}'
                f'[use_cooldown={{seconds:600,cooldown_group:"horizon:{group}"}}] {count}')

    ops = [cmd(f'/forceload add {x0} {z0}', False), {'op': 'wait_chunks', 'chunks': [[x0 >> 4, z0 >> 4]]},
           cmd(f'/fill {x0} {y0 - 1} {z0} {x0 + 15} {y0 - 1} {z0 + 15} stone', expect_result=256),
           cmd(f'/summon cow {x0 + 4.5} {y0} {z0 + 5.5} {{UUID:[I;{TAG},0,0,1],NoAI:1b,PersistenceRequired:1b}}',
               expect_result=1)]
    ops += setup('/clear @s', '/gamemode survival @s', f'/tp @s {x0 + 4.5} {y0} {z0 + 3.5} 0 0',
                 held('snowball', 'cooling', 2))
    ops += [{'op': 'settle'}, {'op': 'use_item'}, cmd('/data get entity @s SelectedItem.count', expect_result=1)]
    ops += setup('/kill @e[type=snowball]')
    for group, left in (('cooling', 4), ('ready', 3)):
        ops += setup(held('wheat', group, 4))
        ops += [{'op': 'mob_interact', 'uuid': cow},
                cmd('/data get entity @s SelectedItem.count', expect_result=left),
                cmd(f'/execute if data entity {cow} {{InLove:0}}')]
    return ops + setup(f'/kill {cow}', '/kill @e[type=experience_orb]', '/kill @e[type=item]', '/clear @s',
                       '/gamemode creative @s', '/tp @s 8.5 230 8.5 0 0',
                       f'/fill {x0} {y0 - 1} {z0} {x0 + 15} {y0 - 1} {z0 + 15} air', f'/forceload remove {x0} {z0}')
