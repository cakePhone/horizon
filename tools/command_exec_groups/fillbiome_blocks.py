"""Fill and filter individual biome blocks without changing adjacent blocks."""

GROUP = 'fillbiome block resolution'


def cases(cmd, setup):
    return [
        *setup('/forceload add 6500 6500 6512 6500'),
        {'op': 'wait_chunks', 'chunks': [[406, 406], [407, 406]]},
        *setup('/fillbiome 6500 200 6500 6503 200 6500 minecraft:forest',
               '/fillbiome 6511 200 6500 6512 200 6500 minecraft:forest',
               '/gamerule max_block_modifications 3'),
        cmd('/fillbiome 6502 200 6500 6500 200 6500 minecraft:desert', expect_result=3),
        cmd('/execute if biome 6502 200 6500 minecraft:desert', expect_result=1),
        cmd('/execute if biome 6503 200 6500 minecraft:forest', expect_result=1),
        cmd('/fillbiome 6500 200 6500 6503 200 6500 minecraft:plains'),
        cmd('/fillbiome 6501 200 6500 6503 200 6500 minecraft:plains replace minecraft:desert', expect_result=2),
        cmd('/execute if biome 6501 200 6500 minecraft:plains', expect_result=1),
        cmd('/execute if biome 6503 200 6500 minecraft:forest', expect_result=1),
        cmd('/fillbiome 6501 200 6500 6503 200 6500 minecraft:desert replace #minecraft:is_forest', expect_result=1),
        cmd('/fillbiome 6511 200 6500 6512 200 6500 minecraft:desert', expect_result=2),
        cmd('/execute if biome 6511 200 6500 minecraft:desert', expect_result=1),
        cmd('/execute if biome 6512 200 6500 minecraft:desert', expect_result=1),
        *setup('/forceload remove 6500 6500 6512 6500', '/gamerule max_block_modifications 32768'),
    ]
