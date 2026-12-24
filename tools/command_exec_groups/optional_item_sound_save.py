"""Distinguish omitted item sounds from explicitly saved sound references."""

GROUP = 'optional item sound save'


def cases(cmd, setup):
    pos = '5 220 5'
    modify = f'/item modify block {pos} container.0 {{type:"minecraft:set_components",components:{{'
    read = f'/data get block {pos} Items[0].components'
    consume = modify + '"minecraft:consumable":'
    equip = modify + '"minecraft:equippable":'
    equipped = ('{slot:"head",can_be_sheared:true,equip_sound:"item.armor.equip_generic",'
                'shearing_sound:"minecraft:item.shears.snip"}}}')
    return [
        *setup(f'/setblock {pos} minecraft:dispenser',
               f'/item replace block {pos} container.0 with minecraft:written_book 2'),
        cmd(consume + '{sound:"entity.generic.eat"}}}', expect_result=1),
        cmd(read + '."minecraft:consumable"'),
        cmd(consume + '{}}}', expect_result=1),
        cmd(read + '."minecraft:consumable"'),
        cmd(consume + '{sound:"minecraft:entity.generic.drink"}}}', expect_result=1),
        cmd(read + '."minecraft:consumable"'),
        cmd(equip + equipped, expect_result=1),
        cmd(read + '."minecraft:equippable"'),
        cmd(equip + '{slot:"head"}}}', expect_result=1),
        cmd(read + '."minecraft:equippable"'),
        *setup(f'/setblock {pos} minecraft:air'),
    ]
