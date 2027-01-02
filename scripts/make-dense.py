#!/usr/bin/env python3
"""Write dense packs without the Rust code, so that it can read them.

    python3 scripts/make-dense.py DIRECTORY [--packs 60] [--seed 1]

It follows docs/dense-format.md and nothing else. The packs go to a new directory
DIRECTORY/python, each named after its number and its pin. They use at random all
that a writer may do and the Rust one does not: every form of a column, numbers
that are longer or wider than they need to be, and names and runs without use.
Every other pack has a table of places, in any order and with values twice, that
has the first words of the keys of its chunks and some others.
The first pack holds the pinned example of docs/ordered2-format.md, the others
random graphs. Some lack a third of their objects, so they are no whole graphs.
"""

import argparse
import random
import struct
import sys
from collections import namedtuple
from pathlib import Path

import dense_reader as dense
import ordered2_reader as reader
from ordered2_reader import (
    BOOL, BYTES, CHILD_VALUE, CHUNK, EDGES, FLOAT, INT, NODES, PIN_SIZE, RESOURCE, REVERSE, ROWS,
    TEXT, U32, U64, U64_MAX, UINT, Refused, digest, require,
)

EXAMPLE = Path(__file__).resolve().parent.parent / "tests" / "data" / "ordered2-history.seg"
EXAMPLE_PIN = bytes.fromhex("be8f02ddbb1d8a85bbdab6c15214b1033543f8908445d611a54c3b5c39ec4154")

SELDOM, SOMETIMES, OFTEN, MOSTLY = 0.05, 0.2, 0.7, 0.95
MANY = 3  # how much more often a column refers to another one
CUT_EVERY = 4  # every fourth pack lacks some of its objects
MAX_TOGETHER = 8  # objects in a block
SIGN = 1 << 63

GRAPH_SIZES = (1, 40, 700)
ROW_SIZES = (0, 0, 1, 2, 5)
LABELS = (b"node", b"Use", b"x")
PROPERTY_NAMES = (b"a", b"b", b"_c", b"Zed", b"long_name_9", b"f", b"g", b"h")
PORTS = (0, 1, 2**32 - 1)
WEIGHTS = (0x3FE0000000000000, 0x3FF0000000000000)  # the bits of 0.5 and 1.0
CONTENT = "aé".encode()
REPEATS = (0, 1, 3, 70)

Record = namedtuple("Record", "key use label origin properties")  # {(name, type): value}


def u64(number):
    return number.to_bytes(U64, "little")


def fold(number, start):
    """The folded distance of a number from another one."""
    return fold_signed((number - start + SIGN) % (2 * SIGN) - SIGN)


def fold_signed(number):
    return 2 * number if number >= 0 else -2 * number - 1


def as_number(kind, value):
    return fold_signed(value) if kind == INT else int(value)


def as_bytes(kind, value):
    return value[0] + u64(value[1]) if kind == RESOURCE else value


class Writer:
    """Makes the parts of a block, and chooses among all ways that are allowed."""

    def __init__(self, chance, places=None):
        self.chance = chance
        # The table of places of the pack, or None.
        self.places = places

    def seldom(self, share):
        return self.chance.random() < share

    def var(self, number):
        groups = [number & (dense.VAR_MORE - 1)]
        while number := number >> dense.VAR_BITS:
            groups.append(number & (dense.VAR_MORE - 1))
        if self.seldom(SELDOM):
            groups += [0] * self.chance.randint(0, dense.MAX_VAR_SIZE - len(groups))
        return bytes([group | dense.VAR_MORE for group in groups[:-1]] + groups[-1:])

    def bits(self, numbers, width):
        """bits(n, w), with anything in what is left of the last byte."""
        used = len(numbers) * width
        size = -(-used // dense.BITS_PER_BYTE)
        joined = self.chance.getrandbits(size * dense.BITS_PER_BYTE) >> used << used
        for place, number in enumerate(numbers):
            joined |= number << place * width
        return joined.to_bytes(size, "little")

    def near(self, numbers):
        least = min(numbers, default=self.chance.randint(0, U64_MAX))
        if numbers and self.seldom(SOMETIMES):
            least = self.chance.choice(numbers)  # smaller ones wrap around
        above = [dense.wrap(number - least) for number in numbers]
        width = max(above, default=0).bit_length()
        if self.seldom(SOMETIMES):
            width = self.chance.randint(width, dense.MAX_WIDTH)
        return self.var(least) + bytes([width]) + self.bits(above, width)

    def table(self, numbers):
        table = list(set(numbers))
        if self.seldom(SOMETIMES):
            table += self.chance.choices(table, k=dense.MAX_TABLE - len(table))
        self.chance.shuffle(table)
        width = (len(table) - 1).bit_length()
        places = [self.place(table, number) for number in numbers]
        return bytes([len(table)]) + b"".join(map(self.var, table)) + self.bits(places, width)

    def place(self, items, wanted):
        """Any of the places where something is."""
        return self.chance.choice([place for place, item in enumerate(items) if item == wanted])

    def column(self, numbers, *others, outer=True):
        """column(n; others) in any form that can hold the numbers. An inner one names no
        place and no other column."""
        numbers = list(numbers)
        if not numbers:
            return b""
        forms = [dense.NEAR, dense.STEPS, dense.VARS]
        if len(set(numbers)) <= dense.MAX_TABLE:
            forms.append(dense.TABLE)
        if others and outer:
            forms += [dense.FIRST_BESIDE] * MANY
        named = self.places is not None and outer
        there = [number in self.places for number in numbers] if named else []
        if any(there):
            forms += [dense.SOME_PLACED] * MANY
        if there and all(there):
            forms += [dense.PLACED] * MANY
        form = self.chance.choice(forms)
        if form == dense.PLACED:
            places = [self.place(self.places, number) for number in numbers]
            return bytes([form]) + self.column(places, outer=False)
        if form == dense.SOME_PLACED:
            # A value that is there can also be given as it is.
            given = [is_there and not self.seldom(SOMETIMES) for is_there in there]
            which = [self.place(self.places, n) + 1 if g else 0 for n, g in zip(numbers, given)]
            rest = [number for number, g in zip(numbers, given) if not g]
            return bytes([form]) + self.column(which, outer=False) + self.column(rest, outer=False)
        if form == dense.FIRST_BESIDE:
            other = self.chance.randrange(len(others))
            shift = self.chance.randrange(dense.SHIFTS)
            pairs = zip(numbers, others[other])
            distances = [fold(number, start << shift) for number, start in pairs]
            return bytes([form + other * dense.SHIFTS + shift]) + self.near(distances)
        if form == dense.STEPS:
            steps = [fold(number, before) for before, number in zip(numbers, numbers[1:])]
            return bytes([form]) + self.var(numbers[0]) + self.near(steps)
        if form == dense.VARS:
            return bytes([form]) + b"".join(map(self.var, numbers))
        return bytes([form]) + (self.near if form == dense.NEAR else self.table)(numbers)

    # ---- Records ----

    def names(self, records):
        """All names in any order, some of them twice or without use."""
        names = {record.label for record in records}
        names.update(name for record in records for name, _ in record.properties)
        names = sorted(names)
        if self.seldom(SOMETIMES):
            names += self.chance.choices(names, k=2)
        if self.seldom(SOMETIMES):
            names.append(b"unused")
        self.chance.shuffle(names)
        return names

    def records(self, keys, values, uses):
        records = [read_record(key, value, uses) for key, value in zip(keys, values)]
        names = self.names(records)
        labels = [self.place(names, record.label) for record in records]
        parts = [self.var(len(names)), *map(dense.named, names), self.column(labels)]
        for label in sorted(set(labels)):
            group = [record for record, other in zip(records, labels) if other == label]
            parts.append(self.group(group, names, uses))
        return b"".join(parts)

    def group(self, records, names, uses):
        keys = [record.key for record in records]
        parts = [self.column([record.origin for record in records], keys)]
        if uses:
            edges, targets, weights, ports, *_ = zip(*(record.use for record in records))
            parts += [self.column(targets, keys), self.column(edges, keys, targets)]
            parts += [self.column(weights), self.column(ports)]
        described = sorted({each for record in records for each in record.properties})
        common = [
            each for each in described
            if all(each in record.properties for record in records) and self.seldom(OFTEN)
        ]
        parts.append(self.var(len(described)))
        for name, kind in described:
            flag = dense.COMMON_FLAG if (name, kind) in common else 0
            parts += [self.var(self.place(names, name)), bytes([kind | flag])]
        for each in common:
            parts.append(self.common([record.properties[each] for record in records], each[1]))
        rare = [each for each in described if each not in common]
        if rare:
            parts.append(self.rare(records, rare))
        return b"".join(parts)

    def common(self, values, kind):
        if kind <= FLOAT:
            return self.column(as_number(kind, value) for value in values)
        pieces = [as_bytes(kind, value) for value in values]
        lengths = b"" if kind == RESOURCE else self.column(map(len, pieces))
        return lengths + b"".join(pieces)

    def rare(self, records, rare):
        listed = [[each for each in rare if each in record.properties] for record in records]
        values = [(each[1], record.properties[each])
                  for record, own in zip(records, listed) for each in own]
        pieces = [as_bytes(kind, value) for kind, value in values if kind > FLOAT]
        return b"".join([
            self.column(map(len, listed)),
            self.column(rare.index(each) for own in listed for each in own),
            self.column(as_number(kind, value) for kind, value in values if kind <= FLOAT),
            self.column(map(len, pieces)),
            *pieces,
        ])

    # ---- Blocks ----

    def plain(self, objects):
        lengths = [self.var(len(raw)) for raw in objects]
        head = bytes([dense.AS_THEY_ARE]) + self.var(len(objects))
        return head + b"".join(lengths + objects)

    def chunks(self, letter, level, objects, numbers):
        """A block of chunks. numbers has the number of every object in the pack."""
        chunks = [chunk_entries(raw) for raw in objects]
        entries = [entry for chunk in chunks for entry in chunk]
        words = list(zip(*(key for key, _ in entries)))
        values = [value for _, value in entries]
        room = sum(map(len, objects))
        if self.seldom(SOMETIMES):
            room = self.chance.randint(room, dense.MAX_ROOM)
        head = bytes([dense.CHUNKS]) + letter.encode() + bytes([level])
        head += self.var(len(chunks)) + self.var(room) + self.column(map(len, chunks))
        if level > 0:
            return head + self.links(words, values, numbers)
        return head + self.leaves(letter, words, values)

    def links(self, words, values, numbers):
        pins, counts = zip(*map(CHILD_VALUE.unpack, values))
        # A digest is allowed for a child that is there too.
        children = [0 if self.seldom(SELDOM) else numbers.get(pin, -1) + 1 for pin in pins]
        parts = [*map(self.column, words), self.column(counts), self.column(children)]
        return b"".join(parts + [pin for pin, child in zip(pins, children) if child == 0])

    def leaves(self, letter, words, values):
        if letter == NODES:
            return self.column(words[0]) + self.records(words[0], values, uses=False)
        if letter == ROWS:
            return self.runs(*words) + self.records(words[0], values, uses=True)
        if letter == EDGES:
            owners = [int.from_bytes(value, "little") for value in values]
            return self.column(owners) + self.column(words[0], owners)
        targets, owners, edges = words
        return (self.column(owners) + self.column(targets, owners)
                + self.column(edges, owners, targets))

    def runs(self, owners, slots):
        """The keys of F. A run can end before it has to, and be empty."""
        runs = []
        for owner, slot in zip(owners, slots):
            follows = runs and (owner, slot) == (runs[-1][0], runs[-1][1] + runs[-1][2])
            if follows and self.seldom(MOSTLY):
                runs[-1][2] += 1
            else:
                runs.append([owner, slot, 1])
        while len(runs) < len(owners) and self.seldom(SOMETIMES):
            empty = [self.chance.randint(0, U64_MAX), self.chance.randint(0, U64_MAX), 0]
            runs.insert(self.chance.randint(0, len(runs)), empty)
        return self.var(len(runs)) + b"".join(map(self.column, zip(*runs)))


def read_record(key, value, uses):
    use = reader.decode_use(value) if uses else None
    declaration = use.declaration if uses else reader.decode_declaration(value)
    properties = {(name.encode(), kind): value for name, kind, value in declaration.properties}
    return Record(key, use, declaration.name.encode(), declaration.origin, properties)


def chunk_entries(raw):
    return reader.decode_object(raw)[1].entries


def count_entries(chunks):
    return sum(len(chunk_entries(raw)) for raw in chunks)


# ---- Packs ----

def split_blocks(objects, chance):
    """[(letter and level, or None for objects as they are, the objects of a block)]."""
    waiting, blocks = {}, []
    for raw in chance.sample(sorted(objects), len(objects)):
        kind, content = reader.decode_object(raw)
        as_chunk = kind == CHUNK and chance.random() < MOSTLY
        where = (content.letter, content.level) if as_chunk else None
        waiting.setdefault(where, []).append(raw)
    for where, together in waiting.items():
        while together:
            size = chance.randint(1, MAX_TOGETHER)
            while where and count_entries(together[:size]) > dense.MAX_ENTRIES_IN_BLOCK:
                size -= 1
            block, together = together[:size], together[size:]
            # A block of chunks has to have an entry.
            blocks.append((where if where and count_entries(block) else None, block))
    chance.shuffle(blocks)
    return blocks


def key_words(objects):
    """The first word of the key of every entry of every chunk."""
    words = []
    for raw in objects:
        kind, content = reader.decode_object(raw)
        if kind == CHUNK:
            words += [key[0] for key, _ in content.entries]
    return words


def places_of(objects, chance):
    """A table of places in any order, with some values twice and some that nobody needs."""
    places = key_words(objects) + [chance.randint(0, U64_MAX) for _ in range(chance.randint(1, 9))]
    places += chance.choices(places, k=chance.randint(0, 5))
    chance.shuffle(places)
    return places


def table_bytes(places, writer):
    """The sections of a table of places, with widths as wide as the writer likes."""
    heads, bits = b"", b""
    for first in range(0, len(places), dense.SECTION_PLACES):
        section = places[first:first + dense.SECTION_PLACES]
        base = min(section)
        if writer.seldom(SOMETIMES):
            base = writer.chance.randint(0, base)
        width = max(number - base for number in section).bit_length()
        if writer.seldom(SOMETIMES):
            width = writer.chance.randint(width, dense.MAX_WIDTH)
        heads += dense.SECTION_HEAD.pack(base, len(bits), width)
        bits += writer.bits([number - base for number in section], width)
    return heads + bits


def make_pack(objects, chance, is_placed=False):
    """Return a pack and its pin."""
    blocks = split_blocks(objects, chance)
    pins = [digest(raw) for _, block in blocks for raw in block]
    numbers = {pin: number for number, pin in enumerate(pins)}
    places = places_of(objects, chance) if is_placed else None
    writer = Writer(chance, places)
    magic = dense.PLACED_MAGIC if is_placed else dense.DENSE_MAGIC
    data, table, first = magic, [], 0
    for where, block in blocks:
        table.append(dense.BLOCK_ENTRY.pack(first, len(data)))
        data += writer.chunks(*where, block, numbers) if where else writer.plain(block)
        first += len(block)
    order = [numbers[pin].to_bytes(U32, "little") for pin in sorted(pins)]
    directory = b"".join(pins + order + table)
    if not is_placed:
        length = len(data) + len(directory) + dense.FOOT.size
        directory += dense.FOOT.pack(len(pins), len(table), len(data), length, magic)
        return data + directory, digest(directory)
    at = len(data) + len(directory)
    directory += table_bytes(places, writer)
    length = len(data) + len(directory) + dense.PLACED_FOOT.size
    foot = (len(pins), len(table), len(data), len(places), at, length, magic)
    directory += dense.PLACED_FOOT.pack(*foot)
    return data + directory, digest(directory)


# ---- What is in them ----

def random_value(kind, chance):
    if kind == BOOL:
        return bytes([chance.randint(0, 1)])
    if kind == INT:
        return struct.pack("<q", chance.choice((0, -1, -SIGN, SIGN - 1, chance.randint(-999, 999))))
    if kind == UINT:
        return u64(chance.choice((0, U64_MAX, chance.randint(0, 99))))
    if kind == FLOAT:
        return struct.pack("<d", chance.choice((0.0, -0.0, 1.5, chance.random())))
    if kind in (TEXT, BYTES):
        content = CONTENT * chance.choice(REPEATS)
        return u64(len(content)) + content
    return chance.randbytes(PIN_SIZE) + u64(chance.randint(0, U64_MAX))


def random_declaration(chance):
    names = sorted(chance.sample(PROPERTY_NAMES, chance.randint(0, len(PROPERTY_NAMES))))
    usual = chance.random() < OFTEN  # each name with the same type as elsewhere
    parts = [u64(chance.randint(1, U64_MAX)), dense.named(chance.choice(LABELS))]
    for name in names:
        types = RESOURCE + 1
        kind = sum(name) % types if usual else chance.randrange(types)
        parts += [dense.named(name), bytes([kind]), random_value(kind, chance)]
    return b"".join(parts)


def random_graph(size, chance):
    """The chunks of the four maps of a graph."""
    highest = chance.choice((3 * size, U64_MAX))
    nodes = {chance.randint(1, highest): random_declaration(chance) for _ in range(size)}
    known, rows, edge = sorted(nodes), {}, 0
    for owner in known:
        for _ in range(chance.choice(ROW_SIZES)):
            edge += chance.randint(1, 3)
            use = edge, chance.choice(known), chance.choice(WEIGHTS), chance.choice(PORTS)
            raw = dense.USE_HEAD.pack(*use) + random_declaration(chance)
            rows.setdefault(owner, []).append(reader.decode_use(raw))
    maps = reader.map_entries(reader.Graph(nodes, rows)).items()
    return {raw for each in maps for raw in reader.build_map(*each)[1].values()}


def choose_objects(number, chance):
    if number == 0:
        return set(reader.check_segment(EXAMPLE.read_bytes(), EXAMPLE_PIN).values())
    objects = random_graph(chance.choice(GRAPH_SIZES), chance)
    if chance.random() < SOMETIMES:
        objects |= random_graph(0, chance)  # empty chunks beside the others
    if number % CUT_EVERY == CUT_EVERY - 1:
        objects = set(chance.sample(sorted(objects), -(-len(objects) * 2 // 3)))
    return objects


def refused_tables():
    """Tables of places that the reader has to refuse when it reads them, and not later."""
    top = dense.SECTION_HEAD.pack(U64_MAX, 0, 1)
    require(dense.read_places(top + bytes([0b00]), 2) == [U64_MAX, U64_MAX], "a table at the top")
    values = [3 * place for place in range(2 * dense.SECTION_PLACES)]
    good = table_bytes(values, Writer(random.Random(0)))
    second = dense.SECTION_HEAD.size
    base, begins, width = dense.SECTION_HEAD.unpack_from(good, second)
    # The same head with its bits one byte later or earlier. The length is still right.
    moved = [good[:second] + dense.SECTION_HEAD.pack(base, at, width)
             + good[second + dense.SECTION_HEAD.size:] for at in (begins + 1, begins - 1)]
    require(dense.read_places(good, len(values)) == values, "a table of two sections")
    for raw, count, what in [(top + bytes([0b10]), 2, "a place beyond 64 bits"),
                             (moved[0], len(values), "bits that begin later"),
                             (moved[1], len(values), "bits that begin earlier")]:
        try:
            dense.read_places(raw, count)
        except Refused:
            continue
        raise Refused(f"a table with {what} was read")


def main():
    parser = argparse.ArgumentParser(description="Write dense packs of every kind.")
    parser.add_argument("directory", type=Path)
    parser.add_argument("--packs", type=int, default=60)
    parser.add_argument("--seed", type=int, default=1)
    arguments = parser.parse_args()
    directory = arguments.directory / "python"
    try:
        refused_tables()
        directory.mkdir(parents=True)
        for number in range(arguments.packs):
            chance = random.Random(f"{arguments.seed} {number}")
            objects = choose_objects(number, chance)
            data, pin = make_pack(objects, chance, is_placed=number % 2 == 1)
            made = {digest(raw): raw for raw in objects}
            require(dense.check_pack(data, pin) == made, f"pack {number} has other objects")
            (directory / f"{number}.{pin.hex()}.pack").write_bytes(data)
    except (Refused, OSError) as error:
        print(f"refused: {error}", file=sys.stderr)
        return 1
    print(f"{arguments.packs} packs in {directory}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
