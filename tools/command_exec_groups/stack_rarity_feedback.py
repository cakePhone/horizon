"""Compare the item-name colours in command feedback to the Java component."""

GROUP = 'command stack rarity feedback'


def cases(cmd, setup):
    return [
        cmd('/give @s minecraft:ominous_bottle 1', expect_result=1),
        cmd('/give @s minecraft:ominous_bottle[!minecraft:rarity] 1', expect_result=1),
        cmd('/give @s minecraft:stick[minecraft:rarity=epic] 1', expect_result=1),
        *setup('/clear @s minecraft:ominous_bottle', '/clear @s minecraft:stick'),
    ]
