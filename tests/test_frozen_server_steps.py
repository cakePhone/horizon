"""Single-step console barriers, using a pipe without any game data."""
from contextlib import contextmanager
from pathlib import Path
import sys
import tempfile
import unittest

from tools.frozen_server_steps import force_load, read_entity_motion, step, wait_for_chunk_border
from tools.test_dedicated_server_parity import Server, game_time


@contextmanager
def console(script):
    with tempfile.TemporaryDirectory() as root:
        directory = Path(root) / 'server'
        directory.mkdir()
        server = Server([sys.executable, '-u', '-c', script], directory, 'console')
        try:
            yield server
        finally:
            server.stop()
            server.process.stdin.close()
            server.process.stdout.close()


class FrozenSteps(unittest.TestCase):
    def test_waits_for_the_whole_rectangle_in_one_round(self):
        # The two chunks are ready on alternate rounds before both become ready.
        with console("""
rounds = {0: 0, 16: 0}
loaded = set()
while (command := input()) != 'stop':
    if command == 'say READY':
        print('READY')
    elif command.startswith('execute if loaded'):
        x = int(command.split()[3])
        rounds[x] += 1
        if rounds[x] >= 3 or x == 16 * (rounds[x] - 1):
            loaded.add(x)
            print('Test passed')
        else:
            loaded.discard(x)
            print('Test failed')
    elif command == 'time query gametime':
        print('The time is 10')
    elif command == 'inspect':
        print('loaded together' if loaded == {0, 16} else 'incomplete')
""") as server:
            force_load(server, 31, 15)
            server.console('inspect')
            self.assertEqual(server.wait_for('loaded together|incomplete', timeout=5).group(), 'loaded together')

    def test_border_waits_for_ticking_and_neighbor_blocks_in_the_same_round(self):
        # The neighbor's blocks are available first, then only the forced
        # chunk is ready. The neighbor never ticks entities.
        with console("""
round_no = 0
while (command := input()) != 'stop':
    if command.startswith('execute if loaded'):
        print('Test passed' if command.endswith('160 -60 0') and round_no >= 1 else 'Test failed')
    elif command.startswith('execute if blocks'):
        if round_no == 1:
            print('That position is not loaded')
        elif command.split()[3:12] == ['176', '-60', '0'] * 3:
            print('Test passed. Count: 1')
    elif command == 'time query gametime':
        round_no += 1
        print('The time is 10')
        if round_no > 8:
            break
    elif command == 'inspect':
        print('ready' if round_no >= 3 else 'incomplete')
""") as server:
            wait_for_chunk_border(server, ticking=(160, 0), neighbor=(176, 0))
            server.console('inspect')
            self.assertEqual(server.wait_for('ready|incomplete', timeout=5).group(), 'ready')

    def test_waits_past_acknowledgment_and_rejects_an_extra_tick(self):
        with console("""
now = 40
delay = 0
while (command := input()) != 'stop':
    if command == 'tick step 1':
        delay = 3
        print('Stepping 1 tick(s)')
    elif command == 'time query gametime':
        if delay:
            delay -= 1
            if not delay:
                now += 1 if now == 40 else 2
        print('The time is', now)
""") as server:
            step(server)
            self.assertEqual(game_time(server), 41)
            with self.assertRaisesRegex(AssertionError, 'from 41 to 43'):
                step(server)

    def test_entity_motion_queries_each_tag_in_order_and_formats_gone_entities(self):
        commands = []
        replies = {
            ('beta', 'Pos'): 'Alpha has the following entity data: [1.5d, -2.0d, 3.25d]',
            ('beta', 'Motion'): 'Alpha has the following entity data: [0.1d, -0.2d, 0.0d]',
            ('alpha', 'Pos'): 'No entity was found',
            ('alpha', 'Motion'): 'No entity was found',
        }

        class FakeServer:
            def __init__(self):
                self.lines = ['[11:59:59 INFO]: stale entity data: [9.0d, 9.0d, 9.0d]']

            def console(self, command):
                commands.append(command)
                if command.startswith('data get'):
                    tag = command.split('tag=', 1)[1].split(',', 1)[0]
                    path = command.rsplit(' ', 1)[1]
                    self.lines.append(f'[12:00:00 INFO]: {replies[tag, path]}')

            def wait_for(self, pattern, timeout=None):
                self.assertions = (pattern, timeout)

        server = FakeServer()
        lines = read_entity_motion(server, 2, ['beta', 'alpha'])
        self.assertEqual(commands, [
            'data get entity @e[tag=beta,limit=1] Pos',
            'data get entity @e[tag=beta,limit=1] Motion',
            'data get entity @e[tag=alpha,limit=1] Pos',
            'data get entity @e[tag=alpha,limit=1] Motion',
            'say END 2',
        ])
        self.assertEqual(server.assertions, (r'END 2\b', 120))
        self.assertEqual(lines, [
            'tick 2 beta pos 1.5 -2.0 3.25 motion 0.1 -0.2 0.0',
            'tick 2 alpha gone',
        ])
