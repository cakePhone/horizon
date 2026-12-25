#!/usr/bin/env python3
"""The items loot engine's shared functions against vanilla 26.4.1 (#27684).

`/loot` and block drops use the items engine, which leaves the functions it has no
version of to the world's. Each case is one loot table with one entry and a list of
functions, on a random sequence of its own. `/loot replace block` rolls it into a chest
and `data get` reports the whole block entity. The block cases replace a wool's own
table, break it and read the dropped item. Every record is compared whole, with no
masks. `test_loot_functions_parity` holds the same functions in the world's engine.
"""
import sys

try:
    from . import test_command_exec_parity as driver
    from . import test_loot_functions_parity as shared
except ImportError:
    import test_command_exec_parity as driver
    import test_loot_functions_parity as shared

fn, count, when, has, item, lore, data, ench = (
    shared.fn, shared.count, shared.when, shared.has, shared.item,
    shared.lore, shared.data, shared.ench)
DISCARD, DRAWS = shared.DISCARD, shared.DRAWS

# What the items engine leaves to the world's, and the functions around them in a case.
SHARED = {'discard', 'filtered', 'sequence', 'set_item', 'furnace_smelt', 'set_custom_data',
          'set_custom_model_data', 'set_enchantments', 'set_lore', 'toggle_tooltips', 'set_instrument',
          'set_ominous_bottle_amplifier', 'set_stew_effect', 'set_banner_pattern', 'set_book_cover',
          'set_writable_book_pages', 'set_written_book_pages', 'exploration_map', 'set_count', 'set_damage'}


def kinds(value):
    """Every function type in a `modifier`."""
    if isinstance(value, list):
        return {kind for entry in value for kind in kinds(entry)}
    if not isinstance(value, dict):
        return set()
    nested = (value.get(key) for key in ('functions', 'on_pass', 'on_fail', 'modifier'))
    return {value['type'].removeprefix('minecraft:')}.union(*map(kinds, nested))


VILLAGE = fn('exploration_map', destination='#minecraft:village', decoration='minecraft:red_x')
NOWHERE = fn('exploration_map', destination='#parity:lf_nowhere')
MAP_ONLY = when(on_fail=DISCARD, predicates=has(map_id={}))
PAGES = fn('set_writable_book_pages', pages=['one', 'two'], mode='append')
WRITTEN = fn('set_written_book_pages', pages=[{'text': 'one'}, {'text': 'two'}], mode='append')
LAYERS = [{'pattern': 'minecraft:creeper', 'color': 'black'}, {'pattern': 'minecraft:border', 'color': 'red'}]
RANDOM_HALF = {'type': 'minecraft:random_chance', 'chance': 0.5}

CASES = [case for case in shared.CASES if kinds(case[2]) <= SHARED] + [
    ('discard', 'diamond', [DISCARD]),
    ('sequence', 'diamond', [fn('sequence', functions=[count(3), lore('append', 'a')]), DRAWS]),
    ('sequence condition', 'diamond', [fn('sequence', functions=[DRAWS], condition=RANDOM_HALF), DRAWS]),
    ('smelt', 'beef', [count(3), fn('furnace_smelt')]),
    ('smelt nothing', 'diamond', [count(3), fn('furnace_smelt')]),
    ('item keeps lore', 'diamond', [lore('append', 'a'), item('stick')]),
    ('custom model data', 'diamond', [
        fn('set_custom_model_data', floats={'values': [1.5], 'mode': 'append'},
           strings={'values': ['a'], 'mode': 'append'}, flags={'values': [True], 'mode': 'append'})]),
    ('enchant', 'diamond_sword', [ench('sharpness', 3), DRAWS]),
    ('enchant a book', 'book', [ench('sharpness', 3)]),
    ('tooltips', 'diamond_sword', [
        ench('sharpness', 1), fn('toggle_tooltips', toggles={'minecraft:enchantments': False})]),
    ('instrument', 'goat_horn', [fn('set_instrument', options='#minecraft:regular_goat_horns'), DRAWS]),
    ('ominous', 'ominous_bottle', [
        fn('set_ominous_bottle_amplifier', amplifier={'type': 'minecraft:uniform', 'min': 0, 'max': 4}), DRAWS]),
    ('stew', 'suspicious_stew', [shared.STEW, DRAWS]),
    ('banner', 'white_banner', [fn('set_banner_pattern', patterns=LAYERS, append=False)]),
    ('book cover', 'written_book', [fn('set_book_cover', title='T', author='A', generation=1), WRITTEN]),
    ('book pages', 'writable_book', [PAGES, PAGES]),
    # `data get` lists components in hash order: `lore` would share `map_id`'s slot, and
    # `item_name` `map_decorations`'s, in an order that changes between Java runs.
    ('map found', 'map', [VILLAGE, fn('set_name', name='M'), MAP_ONLY]),
    ('map found, data after', 'map', [VILLAGE, data('{a:1b}'), fn('set_name', name='M')]),
    ('map not found', 'map', [NOWHERE, lore('append', 'a')]),
    ('map not found, filtered', 'map', [NOWHERE, MAP_ONLY]),
    ('map, then another item', 'map', [VILLAGE, item('stick')]),
    ('map not found, list', 'map', [NOWHERE, when(on_fail=[DISCARD], predicates=has(map_id={}))]),
    ('map not found, sequence', 'map', [
        NOWHERE, when(on_fail=fn('sequence', functions=[DISCARD]), predicates=has(map_id={}))]),
    ('map not found, reference', 'map', [NOWHERE, when(on_fail='parity:lf_drop', predicates=has(map_id={}))]),
    ('maps in a box', 'shulker_box', [fn('set_contents', component='minecraft:container', entries=[
        {'type': 'minecraft:item', 'name': 'minecraft:map', 'modifier': modifier}
        for modifier in ([VILLAGE, MAP_ONLY], [NOWHERE, MAP_ONLY], [NOWHERE])])]),
    ('reference with a condition', 'diamond', [when(items='minecraft:diamond', on_pass='parity:lf_maybe'), DRAWS]),
    ('tag', 'diamond', '#parity:lf_all'),
    ('long flight', 'firework_rocket', [fn('set_fireworks', flight_duration=200), lore('append', 'a')]),
    ('trimmed armour', 'iron_chestplate', [shared.TRIM, lore('append', 'a')]),
    ('mixed potion', 'potion', [shared.patch(potion_contents={
        'potion': 'minecraft:swiftness', 'custom_color': 255,
        'custom_effects': [{'id': 'minecraft:speed', 'duration': 20, 'amplifier': 1}]}), lore('append', 'a')]),
    ('loaded crossbow', 'crossbow', [
        shared.patch(charged_projectiles=[{'id': 'minecraft:arrow'}]), lore('append', 'a')]),
    ('sherds', 'decorated_pot', [shared.patch(pot_decorations={
        'back': {'id': 'minecraft:brick'}, 'front': {'id': 'minecraft:arms_up_pottery_sherd'}}), lore('append', 'a')]),
    ('food', 'diamond', [shared.patch(consumable={'consume_seconds': 3.5}), lore('append', 'a')]),
    ('totem', 'diamond', [shared.patch(death_protection={}), lore('append', 'a')]),
    ('stored levels', 'enchanted_book', [
        shared.patch(stored_enchantments={'minecraft:sharpness': 2}), lore('append', 'a')]),
    ('dyed and named', 'leather_boots', [
        shared.patch(dyed_color=255, custom_name={'text': 'N', 'color': 'red'}, repair_cost=3), lore('append', 'a')]),
]
BLOCKS = [
    ('white', 'diamond', [lore('append', 'a')]),
    ('orange', 'diamond_sword', [ench('sharpness', 3)]),
    ('magenta', 'diamond', [data('{a:1b}'), when(on_pass=count(5), items='diamond')]),
    ('light_blue', 'diamond', [when(on_fail=DISCARD, items='minecraft:stick')]),
    ('yellow', 'raw_iron', [count(2), fn('furnace_smelt')]),
    ('lime', 'diamond', '#parity:lf_all'),
    ('pink', 'diamond', [fn('sequence', functions=[lore('append', 'a'), DRAWS]), DRAWS]),
    ('gray', 'map', [VILLAGE, MAP_ONLY]),
    ('light_gray', 'map', [NOWHERE, MAP_ONLY]),
]
PACK_FILES = {
    **shared.PACK_FILES,
    'item_modifier/lf_drop.json': DISCARD,
    'item_modifier/lf_maybe.json': {**count(3), 'condition': RANDOM_HALF},
    'tags/worldgen/structure/lf_nowhere.json': {'values': []},
}


def table(kind, name, functions, sequence):
    return {'type': f'minecraft:{kind}', 'random_sequence': sequence, 'pools': [{'rolls': 1, 'entries': [
        {'type': 'minecraft:item', 'name': f'minecraft:{name}', 'modifier': functions}]}]}


def loot_tables():
    tables = {f'parity:lf_{i}': table('chest', name, functions, f'parity:lf_{i}')
              for i, (_, name, functions) in enumerate(CASES)}
    for color, name, functions in BLOCKS:
        tables[f'minecraft:blocks/{color}_wool'] = table('block', name, functions, f'parity:{color}')
    return tables


def program():
    ops = []

    def cmd(text, label, result=None, admission=True):
        op = dict(op='cmd', cmd=text, label=label, admission=admission)
        if result is not None:
            op['expect_result'] = result
        ops.append(op)

    cmd('/tick freeze', 'freeze')
    cmd('/gamerule spawn_mobs false', 'no-spawns')
    cmd('/gamerule random_tick_speed 0', 'no-random-ticks')
    cmd('/forceload add 0 0 15 31', 'forceload', 2)
    ops.append(dict(op='settle', required_chunks=[[0, 0], [0, 1]]))
    cmd('/fill 0 199 0 15 199 31 stone', 'floor', 512)
    cmd('/fill 0 203 0 15 203 31 stone', 'second-floor', 512)
    cmd('/tp @s 15.5 200 15.5 0 0', 'owner-position', 1)
    for i, (label, _, _) in enumerate(CASES):
        # A gap on every side, so no two chests join.
        at = f'{2 * (i % 8)} {200 + 4 * (i // 128)} {2 * (i // 8 % 16)}'
        cmd(f'/setblock {at} chest', f'{label}: place', 1)
        cmd(f'/loot replace block {at} container.0 loot parity:lf_{i}', f'{label}: roll', admission=False)
        cmd(f'/data get block {at}', f'{label}: chest', admission=False)
    for i, (color, _, _) in enumerate(BLOCKS):
        x, z = 1 + 2 * (i % 7), 1 + 2 * (i // 7)
        at = f'{x} 207 {z}'
        # Not what a wild animal dropped nearby.
        drops = f'@e[type=item,x={x},y=207,z={z},distance=..3,limit=1]'
        cmd(f'/setblock {at} {color}_wool', f'{color}: place', 1)
        cmd(f'/setblock {at} air destroy', f'{color}: break', 1)
        cmd(f'/data get entity {drops} Item', f'{color}: drop', admission=False)
        cmd(f'/kill {drops}', f'{color}: clear', admission=False)
    cmd('/forceload remove 0 0 15 31', 'cleanup-force', 2)
    return ops


def main():
    build = shared.work_dir('items-loot-functions-')
    ops = program()
    recorded = [op for op in ops if op['op'] == 'cmd' and op.get('record', True)]
    driver.corpus_module.groups = lambda: [('Items loot functions', ops)]
    driver.corpus_module.advancement_loot_fixtures = lambda groups: ({}, loot_tables())
    shared.install_pack_files(PACK_FILES)
    sys.argv.append('--allow-gaps')
    driver.main()
    shared.compare(build, recorded)


if __name__ == '__main__':
    main()
