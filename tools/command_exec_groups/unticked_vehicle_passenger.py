"""A rider keeps its Y if its mob vehicle did not get a tick."""

GROUP = 'armor stand rider on an unticked vehicle'


def cases(cmd, setup):
    chunks = [[334, 256]]
    stand = '46555a5a-0000-005e-0000-000000000001'
    pig = '46555a5a-0000-005e-0000-000100000001'

    def observe():
        return [cmd(f'/data get entity {stand} Pos[1] 1000', expect_result=300000),
                cmd(f'/data get entity {pig} PortalCooldown', expect_result=100)]

    return [
        *setup('/forceload add 5344 4096'),
        {'op': 'wait_chunks', 'chunks': chunks},
        {'op': 'settle', 'required_chunks': chunks},
        *setup('/fill 5344 299 4096 5359 299 4111 minecraft:stone'),
        cmd('/summon minecraft:armor_stand 5349.5 300 4101.5 '
            '{UUID:[I;1179998810,94,0,1],NoGravity:1b}'),
        cmd('/summon minecraft:pig 5349.5 300 4101.5 '
            '{UUID:[I;1179998810,94,1,1],NoGravity:1b,NoAI:1b,PersistenceRequired:1b,PortalCooldown:100}'),
        cmd(f'/ride {stand} mount {pig}'),
        *observe(),
        *setup('/forceload remove 5344 4096'),
        {'op': 'tick', 'n': 1, 'allow_chunk_io': True},
        *observe(),
        {'op': 'tick', 'n': 59, 'allow_chunk_io': True},
        cmd('/execute unless loaded 5344 300 4096', expect_result=1),
        cmd(f'/execute unless entity {stand}', expect_result=1),
        cmd(f'/execute unless entity {pig}', expect_result=1),
        *setup('/forceload add 5344 4096'),
        {'op': 'wait_chunks', 'chunks': chunks},
        *observe(),
        *setup(f'/kill {stand}', f'/kill {pig}',
               '/fill 5344 299 4096 5359 299 4111 minecraft:air', '/forceload remove 5344 4096'),
    ]
