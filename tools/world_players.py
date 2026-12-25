#!/usr/bin/env python3
"""Give load-test bots the saved data of a world copy's N most recently active players.

A server benchmark on a copy of a real world is only fair when the bots stand where players stood, in the same
dimensions, with the same inventories: `horizon-bots` log in offline as Bot0, Bot1... and the server loads
`players/data/<offline uuid>.dat` for each. This copies the saved data (position, dimension, inventory,
advancements, statistics) of the N players whose files changed last (the most recently active) to the bots' own
offline UUIDs, in a COPY of the world:

    python3 tools/world_players.py WORLD_COPY 100
    python3 tools/world_players.py WORLD_COPY 100 --extra Tester0=minecraft:overworld --extra Tester1=minecraft:the_end

- `WORLD_COPY` is the world folder (it holds `level.dat` and `players/`). It is changed in place: copy the world
  first (`tools/server_bench.py --world` does, per run). The tool refuses a folder inside this repository's
  tracked tree: player data is private and is never committed, so keep copies outside the checkout, or under
  the ignored `.local/`.
- `--extra NAME=DIMENSION` gives one more offline name the data of the most recent player who was in that
  dimension (a tester who must start in the End, say). The extras choose first, so the bots get the most recent
  players that are left. Repeat it for more.
- `--prefix` names the bots (default `Bot`): Bot0 is the most recent player.
- Which real player went to which bot is written to `bot-sources.json` next to the world copy, not printed: it
  names real players. Only counts per dimension are printed.
- A player's saved data with a damaged file is skipped; the next one takes the place.
- Generated destination UUIDs are remembered privately in .horizon-bot-uuids.json inside the world copy,
  so later runs with different counts, prefixes or extras never select previous clones as source players.
  Older copies prepared before this history existed should be recreated from a fresh original if their old
  clone destinations are unknown. The history contains only destination UUIDs, not source mappings.
- A world copy's preparations are exclusive: a second invocation while one is running refuses.
  An empty .horizon-bot-uuids.lock remains as a coordination file (no player data); closing the lock handle
  (also on process exit) releases it. This coordinates cooperating preparations, not game processes.
"""

import argparse
import gzip
import hashlib
import io
import json
import math
import os
import shutil
import struct
import stat
import subprocess
import sys
import tempfile
import uuid
import zlib
from pathlib import Path
from contextlib import contextmanager

try:
    from . import file_lock
except ImportError:  # running as a script
    import file_lock

ROOT = Path(__file__).resolve().parent.parent
BOT_UUID_HISTORY = '.horizon-bot-uuids.json'
BOT_UUID_LOCK = '.horizon-bot-uuids.lock'


def offline_uuid(name):
    """The UUID an offline-mode server gives a player (UUID.nameUUIDFromBytes("OfflinePlayer:" + name))."""
    h = bytearray(hashlib.md5(('OfflinePlayer:' + name).encode()).digest())
    h[6] = (h[6] & 0x0F) | 0x30
    h[8] = (h[8] & 0x3F) | 0x80
    return uuid.UUID(bytes=bytes(h))


# A small NBT reader and writer that keeps every tag as it was: payloads stay raw bytes, lists and compounds
# are tuples, so a player's file is written back byte for byte apart from the UUID.

def read_payload(f, tag):
    if tag == 1:
        return f.read(1)
    if tag == 2:
        return f.read(2)
    if tag in (3, 5):
        return f.read(4)
    if tag in (4, 6):
        return f.read(8)
    if tag == 7:
        n = f.read(4)
        return n + f.read(struct.unpack('>i', n)[0])
    if tag == 8:
        n = f.read(2)
        return n + f.read(struct.unpack('>H', n)[0])
    if tag == 9:
        element = f.read(1)[0]
        count = struct.unpack('>i', f.read(4))[0]
        return ('list', element, [read_payload(f, element) for _ in range(count)])
    if tag == 10:
        items = []
        while True:
            kind = f.read(1)[0]
            if kind == 0:
                return ('compound', items)
            length = struct.unpack('>H', f.read(2))[0]
            name = f.read(length)
            items.append((kind, name, read_payload(f, kind)))
    if tag == 11:
        n = f.read(4)
        return n + f.read(4 * struct.unpack('>i', n)[0])
    if tag == 12:
        n = f.read(4)
        return n + f.read(8 * struct.unpack('>i', n)[0])
    raise ValueError(f'unknown NBT tag {tag}')


def write_payload(out, tag, value):
    if tag == 9:
        _, element, items = value
        out.write(bytes([element]))
        out.write(struct.pack('>i', len(items)))
        for item in items:
            write_payload(out, element, item)
    elif tag == 10:
        for kind, name, payload in value[1]:
            out.write(bytes([kind]))
            out.write(struct.pack('>H', len(name)))
            out.write(name)
            write_payload(out, kind, payload)
        out.write(b'\0')
    else:
        out.write(value)


def read_nbt(data):
    """(root name, root compound) of a gzip-compressed NBT file's bytes."""
    try:
        f = io.BytesIO(gzip.decompress(data))
    except zlib.error as error:
        raise ValueError('invalid compressed player data') from error
    tag = f.read(1)[0]
    if tag != 10:
        raise ValueError('the root is not a compound')
    length = struct.unpack('>H', f.read(2))[0]
    name = f.read(length)
    return name, read_payload(f, 10)


def write_nbt(name, root):
    out = io.BytesIO()
    out.write(b'\x0a')
    out.write(struct.pack('>H', len(name)))
    out.write(name)
    write_payload(out, 10, root)
    return gzip.compress(out.getvalue())


def field(root, key):
    for kind, name, payload in root[1]:
        if name == key.encode():
            return kind, payload
    return None, None


def describe(root):
    """((x, y, z), dimension) a player's data says; either may be None."""
    pos_kind, pos = field(root, 'Pos')
    dim_kind, dim = field(root, 'Dimension')
    xyz = dimension = None
    if pos_kind is not None:
        if pos_kind != 9 or pos[1] != 6 or len(pos[2]) != 3:
            raise ValueError('Pos must be a list of three doubles')
        coordinates = tuple(struct.unpack('>d', d)[0] for d in pos[2])
        if not all(math.isfinite(value) for value in coordinates):
            raise ValueError('Pos contains a nonfinite coordinate')
        xyz = tuple(round(value) for value in coordinates)
    if dim_kind is not None:
        if dim_kind != 8 or len(dim) < 2 or struct.unpack('>H', dim[:2])[0] != len(dim) - 2:
            raise ValueError('Dimension must be a counted NBT string')
        dimension = dim[2:].decode()
    return xyz, dimension


def with_uuid(root, new):
    """The compound with its UUID replaced by `new` (a uuid.UUID)."""
    ints = struct.unpack('>4i', new.bytes)
    items = [(k, n, p) for k, n, p in root[1] if n != b'UUID']
    items.append((11, b'UUID', struct.pack('>i', 4) + struct.pack('>4i', *ints)))
    return ('compound', items)


def write_player_data(path, encoded):
    """Publish the new NBT only after its complete write and close succeed."""
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode='wb', dir=path.parent, prefix='.' + path.name + '.',
                                         delete=False) as f:
            temporary = Path(f.name)
            if f.write(encoded) != len(encoded):
                raise OSError('incomplete player data write')
        os.replace(temporary, path)
        temporary = None
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def clone(world, source, name):
    """The saved data of the player `source` (a UUID string), given to the offline player `name`. Returns the
    new UUID and (position, dimension). Advancements and statistics are copied as they are."""
    data = world / 'players' / 'data'
    root_name, root = read_nbt((data / f'{source}.dat').read_bytes())
    # Read before anything is written: a damaged file leaves no half-made bot behind.
    described = describe(root)
    new = offline_uuid(name)
    encoded = write_nbt(root_name, with_uuid(root, new))
    sidecars = []
    # The world copy can contain nested symlinks (copy_world preserves them).
    # Resolve both leaf paths and their directory before modifying any clone.
    # A missing source may be a dangling link outside the copy too.
    try:
        resolved_world = world.resolve()
        for sub in ('advancements', 'stats'):
            folder = world / 'players' / sub
            saved = folder / f'{source}.json'
            destination = folder / f'{new}.json'
            if not all(path.resolve().is_relative_to(resolved_world)
                       for path in (folder, saved, destination)):
                raise RuntimeError(f'could not prepare {name}: {sub} sidecar outside the world copy')
            if any(path.exists() and not path.is_file() for path in (saved, destination)):
                raise RuntimeError(f'could not prepare {name}: {sub} sidecar is not a file')
            sidecars.append((saved, destination, saved.exists()))
        # Remove stale sidecars before replacing the bot's NBT or copying its
        # new records. A failed write is a preparation error, not a bad source
        # to silently skip: the benchmark must not launch a partially updated bot.
        for saved, destination, present in sidecars:
            if not present:
                destination.unlink(missing_ok=True)
        for saved, destination, present in sidecars:
            if present:
                shutil.copyfile(saved, destination)
        write_player_data(data / f'{new}.dat', encoded)
    except OSError as e:
        raise RuntimeError(f'could not prepare {name}: {type(e).__name__}') from None
    return new, described


def recent_players(world):
    """The UUIDs of the players with saved data, the most recently active first (the data file's change time)."""
    data = world / 'players' / 'data'
    files = [e for e in os.scandir(data) if e.name.endswith('.dat')]
    files.sort(key=lambda e: (e.stat().st_mtime, e.name), reverse=True)
    return [e.name[:-4] for e in files]


def in_repository(path):
    """Whether `path` is inside this repository's work tree and not ignored by git (a place a commit could take
    it from)."""
    path = path.resolve()
    try:
        path.relative_to(ROOT)
    except ValueError:
        return False
    ignored = subprocess.run(['git', 'check-ignore', '-q', str(path)], cwd=ROOT).returncode == 0
    return not ignored


def read_bot_uuids(world):
    """The generated destination UUIDs recorded for this world copy (never source UUIDs)."""
    path = world / BOT_UUID_HISTORY
    try:
        if path.is_symlink() or (path.exists() and not path.is_file()):
            raise ValueError('not a regular history file')
        if not path.exists():
            return set()
        saved = json.loads(path.read_text(encoding='utf-8'))
        if not isinstance(saved, list):
            raise ValueError('invalid bot UUID history')
        for u in saved:
            if not isinstance(u, str):
                raise ValueError('invalid bot UUID history')
            parsed = uuid.UUID(u)
            if str(parsed) != u or parsed.version != 3:
                raise ValueError('invalid offline bot UUID')
        return set(saved)
    except (OSError, ValueError) as e:
        raise RuntimeError(f'could not read bot UUID history: {type(e).__name__}') from None


def write_bot_uuids(world, uuids):
    """Replace the private history in one write; the old file survives a failed replace."""
    path = world / BOT_UUID_HISTORY
    temporary = None
    try:
        try:
            if path.is_symlink() or (path.exists() and not path.is_file()):
                raise ValueError('not a regular history file')
            with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', dir=world,
                                             prefix=BOT_UUID_HISTORY + '.', delete=False) as f:
                temporary = Path(f.name)
                json.dump(sorted(uuids), f)
                f.write('\n')
            os.chmod(temporary, 0o600)
            os.replace(temporary, path)
            temporary = None
        finally:
            if temporary is not None:
                temporary.unlink(missing_ok=True)
    except (OSError, ValueError) as e:
        raise RuntimeError(f'could not write bot UUID history: {type(e).__name__}; '
                           'some clones may already have been written, recreate a fresh world copy before retrying') from None


def _regular_empty_lock(info):
    return (stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_size == 0
            and not (getattr(info, 'st_file_attributes', 0)
                     & getattr(stat, 'FILE_ATTRIBUTE_REPARSE_POINT', 0)))


@contextmanager
def preparation_lock(world):
    """One stable lock inode for this copy, held until preparation exits."""
    path = world / BOT_UUID_LOCK
    flags = (os.O_RDWR | getattr(os, 'O_BINARY', 0) | getattr(os, 'O_NOFOLLOW', 0)
             | getattr(os, 'O_NONBLOCK', 0))
    fd = None
    try:
        try:
            fd = os.open(path, flags | os.O_CREAT | os.O_EXCL, 0o600)
        except FileExistsError:
            # Never follow a pre-existing link or open a device/FIFO as our lock.
            if not _regular_empty_lock(path.lstat()):
                raise ValueError('not a regular empty preparation lock file')
            fd = os.open(path, flags)
        opened, current = os.fstat(fd), path.lstat()
        if not (_regular_empty_lock(opened) and _regular_empty_lock(current)
                and os.path.samestat(opened, current)):
            raise ValueError('not the regular empty preparation lock file')
        handle = os.fdopen(fd, 'r+b')
        fd = None
    except (OSError, ValueError) as error:
        if fd is not None:
            os.close(fd)
        raise RuntimeError(f'could not open world preparation lock: {error}') from None

    # Leave the empty lock file in place: deleting its name would let another
    # opener lock a different inode while the first one still held its handle.
    with handle:
        try:
            locked = file_lock.lock(handle, wait=False)
        except OSError as error:
            raise RuntimeError(f'could not acquire world preparation lock: {error}') from None
        if not locked:
            raise RuntimeError('could not acquire world preparation lock: another preparation may be in progress')
        yield


def assign(world, count, prefix='Bot', extras=()):
    """Gives each (NAME, DIMENSION) of `extras` the most recent player in that dimension, then Bot0..Bot{count-1}
    the `count` most recent players left. Returns {name: {source, uuid, dim, pos}}."""
    return _prepare(world, count, prefix, extras)


def _prepare(world, count, prefix, extras, map_target=None):
    extras = tuple(extras)
    destinations = {f'{prefix}{i}' for i in range(count)}
    for name, _ in extras:
        if name in destinations:
            raise SystemExit(f'duplicate destination name: {name}')
        destinations.add(name)
    with preparation_lock(world):
        result = _assign_locked(world, count, prefix, extras, destinations)
        if map_target is not None:
            map_target.write_text(json.dumps(result, indent=1) + '\n')
            os.chmod(map_target, 0o600)
        return result


def _assign_locked(world, count, prefix, extras, destinations):
    out = {}
    used = set()
    # A bot's own file from an earlier run is no player to copy, including
    # destinations no longer requested by this run.
    history = read_bot_uuids(world)
    mine = history | {str(offline_uuid(name)) for name in destinations}
    pending = [p for p in recent_players(world) if p not in mine]

    def take(name, wanted=None):
        for source in pending:
            if source in used:
                continue
            try:
                root = read_nbt((world / 'players' / 'data' / f'{source}.dat').read_bytes())[1]
                xyz, dim = describe(root)
                if not dim or not xyz or len(xyz) != 3:
                    raise ValueError('no saved location')
            except (OSError, ValueError, EOFError, IndexError, struct.error) as e:
                used.add(source)
                print(f'skip a damaged player file: {type(e).__name__}', file=sys.stderr)
                continue
            if wanted is not None and dim != wanted:
                continue
            used.add(source)
            try:
                new, _ = clone(world, source, name)
            except (OSError, ValueError, EOFError, IndexError, struct.error):
                continue
            out[name] = {'source': source, 'uuid': str(new), 'dim': dim, 'pos': xyz}
            return True
        return False

    failure = None
    try:
        # The extras choose first, so a tester can always start in a dimension few players are in.
        for name, wanted in extras:
            if not take(name, wanted):
                raise SystemExit(f'no player left who was in {wanted} for {name}')
        for i in range(count):
            if not take(f'{prefix}{i}'):
                break
    except (Exception, SystemExit) as error:
        failure = error
        raise
    finally:
        # Record all completed clones even when later preparation fails. This
        # only tracks successful copies, not a crash-safe transaction.
        if out:
            try:
                write_bot_uuids(world, history | {entry['uuid'] for entry in out.values()})
            except RuntimeError as history_error:
                if failure is None:
                    raise
                # Both causes must survive in str(error), including the history
                # recovery advice used by command-line and benchmark callers.
                raise RuntimeError(f'{failure}; {history_error}') from None
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('world', type=Path, help='a COPY of the world folder (changed in place)')
    parser.add_argument('count', type=int, help='bots: Bot0..BotN-1')
    parser.add_argument('--prefix', default='Bot')
    parser.add_argument('--extra', action='append', default=[], metavar='NAME=DIMENSION',
                        help='one more name that gets the next recent player in that dimension')
    parser.add_argument('--map', type=Path, default=None,
                        help='where the bot to player map goes (default bot-sources.json beside the world)')
    args = parser.parse_args()
    world = args.world.resolve()
    if not (world / 'players' / 'data').is_dir():
        raise SystemExit(f'{world} has no players/data: give the world folder')
    if in_repository(world):
        raise SystemExit(f'{world} is inside the repository: player data is never committed. Use a copy outside it '
                         '(or under the ignored .local/).')
    target = (args.map or world.parent / 'bot-sources.json').resolve()
    if (target.name.casefold() == BOT_UUID_HISTORY.casefold()
            or target == (world / BOT_UUID_HISTORY).resolve()):
        raise SystemExit(f'{target} is the reserved bot UUID history file, choose a different --map')
    if target.name.casefold() == BOT_UUID_LOCK.casefold():
        raise SystemExit(f'{target} is the reserved bot UUID preparation lock, choose a different --map')
    if in_repository(target):
        raise SystemExit(f'{target} is inside the repository: the map names real players')
    extras = []
    for item in args.extra:
        name, _, dim = item.partition('=')
        if not name or not dim:
            raise SystemExit(f'--extra {item}: use NAME=DIMENSION')
        extras.append((name, dim))
    try:
        result = _prepare(world, args.count, args.prefix, extras, target)
    except RuntimeError as e:
        raise SystemExit(str(e)) from None
    per_dimension = {}
    for entry in result.values():
        per_dimension[entry['dim']] = per_dimension.get(entry['dim'], 0) + 1
    print(f'{len(result)} players cloned: {json.dumps(per_dimension, sort_keys=True)}; map in {target}')


if __name__ == '__main__':
    sys.exit(main())
