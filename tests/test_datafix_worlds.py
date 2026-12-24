"""Pure-Python tests for tools/datafix_worlds.py's decoder and configuration loop.

No server, network, JVM or Mojang data is needed: packet buffers and a
byte-recording socket stand-in exercise the actual Bot methods.
"""
import contextlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

# datafix_worlds resolves its writable root at import time; keep it off any real
# player data by pointing it at a scratch directory before importing the module.
os.environ.setdefault('HORIZON_DATAFIX_ROOT', tempfile.mkdtemp(prefix='horizon-u02-'))

from tools import datafix_worlds  # noqa: E402


def read_varint(raw_hex):
    """Decode a hex byte string with a Bot that has no socket, only a buffer."""
    bot = datafix_worlds.Bot.__new__(datafix_worlds.Bot)
    bot.buffer = bytearray(bytes.fromhex(raw_hex))
    return bot.read_varint()


class BotReadVarint(unittest.TestCase):
    def test_canonical_encodings_decode_identically(self):
        cases = {
            '00': 0,
            '01': 1,
            '7f': 127,
            '8001': 128,
            'ffffffff07': 2147483647,
        }
        for raw, expected in cases.items():
            with self.subTest(raw=raw):
                self.assertEqual(read_varint(raw), expected)

    def test_overlong_varint_raises(self):
        # Five 0x80 continuation bytes then 0x01: a sixth group must be refused,
        # as vanilla VarInt.read does, instead of decoding to 2**35.
        with self.assertRaisesRegex(ValueError, 'VarInt too big'):
            read_varint('808080808001')


class BotConfiguration(unittest.TestCase):
    def test_26_4_compression_is_enabled_after_the_options_acknowledgment(self):
        # A threshold of 256 followed by a LoginFinished profile (UUID, name,
        # zero properties, and compression option bit). The configuration
        # finish packet uses the new uncompressed-under-threshold framing.
        setup = b'\x03\x03\x80\x02'
        profile = b'\x02' + b'\x00' * 16 + b'\x08Upgrader\x00'
        for wire, expected in (
            (setup + b'\x1c' + profile + b'\x02\x02\x00\x03',
             [b'\x01\x03', b'\x02\x00\x03']),
            (setup + b'\x02\x06\x02\x1d\x00' + profile + b'\x00\x02\x00\x03',
             [b'\x01\x05', b'\x02\x00\x03', b'\x02\x00\x03']),
        ):
            with self.subTest(wire=wire.hex()):
                bot = datafix_worlds.Bot.__new__(datafix_worlds.Bot)
                bot.protocol = 778
                bot.threshold = -1
                bot.buffer = wire
                sent = []
                bot.sock = SimpleNamespace(sendall=sent.append)

                bot.finish_login()
                bot.configure()

                self.assertEqual(sent, expected)
                self.assertEqual(bot.buffer, b'')

    def test_unrelated_uuid_payload_does_not_abort_configuration(self):
        bot = datafix_worlds.Bot.__new__(datafix_worlds.Bot)
        bot.protocol = 766
        bot.threshold = -1
        # Resource-pack UUID, empty URL/hash, and false required/prompt flags.
        # Its UUID prefix is not a VarInt and must not abort known-packs detection.
        resource_pack = b'\x80' * 5 + b'\x00' * 11 + b'\x00' * 4
        bot.buffer = (b'\x15\x09' + resource_pack
                      + b'\x18\x0e\x01\x09minecraft\x04core\x061.20.5'
                      + b'\x01\x03')
        sent = []
        bot.sock = SimpleNamespace(sendall=sent.append)

        bot.configure()

        # Actual wire frames: no response to the unrelated payload, then an empty
        # known-packs selection and the finish-configuration acknowledgment.
        self.assertEqual(sent, [b'\x02\x07\x00', b'\x01\x03'])


class Shards(unittest.TestCase):
    def test_a_shard_makes_and_checks_its_own_worlds_and_together_they_check_every_one(self):
        sys.path.insert(0, str(Path(datafix_worlds.__file__).parent))
        import datafix_worlds as tool  # the module the harness imports
        import test_datafix_parity as harness
        checked = []
        for index in range(1, harness.PARITY_SHARDS + 1):
            with tempfile.TemporaryDirectory() as folder, contextlib.ExitStack() as stack:
                root, made, mine = Path(folder), [], []

                def generate(command, **_):
                    made.extend(command[2:])
                    for name in command[2:]:
                        for world in (name, *(also for also, by in tool.MADE_WITH.items() if by == name)):
                            directory = tool.worlds_dir(world) / world
                            directory.mkdir(parents=True)
                            (directory / 'level.dat').touch()
                            (directory / 'datafix-source.json').write_text(json.dumps({'data_version': 1}))
                for patch in (mock.patch.object(harness, 'LOCAL', root), mock.patch.object(harness, 'WORLDS', root / 'worlds'),
                              mock.patch.object(harness, 'RUN', root / 'run'), mock.patch.object(tool, 'LOCAL', root),
                              mock.patch.object(harness.subprocess, 'run', generate),
                              mock.patch.object(harness, 'coverage_26_4', return_value={}),
                              mock.patch.object(harness, 'java_classpath', lambda: ''),
                              mock.patch.object(harness, 'run_vanilla', lambda path, world, *_: mine.append(world.name)),
                              mock.patch.object(sys, 'argv', ['datafix', '--vanilla-only']),
                              mock.patch.dict(os.environ, {'PARITY_SHARD': f'{index}/{harness.PARITY_SHARDS}'}),
                              contextlib.redirect_stdout(io.StringIO())):
                    stack.enter_context(patch)
                harness.main()
                self.assertEqual(set(made), {tool.MADE_WITH.get(world, world) for world in mine})
                checked += mine
        self.assertEqual(sorted(checked), sorted([*tool.VERSIONS, *tool.VARIANTS, '1.12.2-flat']))

    def test_a_shard_of_a_band_is_refused_not_cut_short(self):
        sys.path.insert(0, str(Path(datafix_worlds.__file__).parent))
        import test_datafix_parity as harness
        with mock.patch.object(sys, 'argv', ['datafix', '--band', '3000', '--vanilla-only']), \
                mock.patch.dict(os.environ, {'PARITY_SHARD': '1/6'}), \
                contextlib.redirect_stderr(io.StringIO()) as said, self.assertRaises(SystemExit):
            harness.main()
        self.assertIn('without PARITY_SHARD', said.getvalue())


if __name__ == '__main__':
    unittest.main()
