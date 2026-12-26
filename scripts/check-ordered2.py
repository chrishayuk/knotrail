#!/usr/bin/env python3
"""Damage the example segment in many ways and require a refusal each time.

Three groups: plain damage, damage whose outer digests were made correct again,
and forged histories in which every digest is correct and one rule is broken.
"""

import os
import struct
import sys
from collections import Counter, deque

import ordered2_reader as reader
from ordered2_reader import Graph, Refused, digest

DATA = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../tests/data")
EXAMPLE = os.path.join(DATA, "ordered2-history.seg")
# What the Rust code says about the example: the segment, then every commit.
SUMMARY = os.path.join(DATA, "ordered2-history.txt")
LISTING = os.path.join(DATA, "ordered2-typed.txt")
LISTED = 1  # position in the summary of the commit that is spelled out
# Set to a new directory to keep each forged history, so that tests/pinned.rs
# can ask the Rust code about the same ones.
EXPORT = os.environ.get("KNOTRAIL_FORGED")

with open(SUMMARY) as summary_file:
    SEGMENT_LINE, *COMMIT_LINES = summary_file.read().splitlines()


def pin_in(line):
    return bytes.fromhex(line.split()[1])


SEGMENT_PIN, TIP = pin_in(SEGMENT_LINE), pin_in(COMMIT_LINES[-1])

HEADER = reader.SEGMENT_HEADER.size
ENTRY = reader.DIRECTORY_ENTRY.size
LENGTH_FIELD = 16  # offset of the segment length in the header
OBJECT_COUNT = struct.Struct("<Q")
FUZZ_FLIPS = 200
TRUNCATIONS = 600
ONE = struct.pack("<d", 1.0)
NAN = struct.pack("<d", float("nan"))
INFINITY = struct.pack("<d", float("-inf"))


# ---- Building bytes ----

def u8(number):
    return number.to_bytes(1, "little")


def u32(number):
    return number.to_bytes(4, "little")


def u64(number):
    return number.to_bytes(8, "little")


def blob(raw):
    return u64(len(raw)) + raw


def name(text):
    return u8(len(text)) + text.encode()


def declaration(label="Thing", *properties, origin=1):
    return u64(origin) + name(label) + b"".join(properties)


def prop(text, kind, value):
    return name(text) + u8(kind) + value


def use(edge, target, weight=ONE, role=None):
    return u64(edge) + u64(target) + weight + u32(0) + (role or declaration("role"))


def obj(kind, content=b"", detail=reader.NO_DETAIL):
    return reader.OBJECT_MAGIC + kind.encode() + detail + content


def edits(*items):
    return obj(reader.EDITS, u64(len(items)) + b"".join(items))


def commit(parents, state, changes):
    return obj(reader.COMMIT, u64(len(parents)) + b"".join(parents) + state + changes)


# ---- Building segments ----

def build_segment(objects, order=None):
    """Return (bytes, pin) of a correct segment with these {pin: bytes}."""
    start = HEADER + ENTRY * len(objects)
    body, places = b"", {}
    for pin in order or objects:
        raw = objects[pin]
        places[pin] = (start + len(body), len(raw))
        body += raw.ljust(reader.aligned(len(raw)), b"\0")
    directory = b"".join(reader.DIRECTORY_ENTRY.pack(pin, *places[pin]) for pin in sorted(objects))
    header = reader.SEGMENT_HEADER.pack(
        reader.SEGMENT_MAGIC, len(objects), start + len(body), 0)
    return header + directory + body, digest(header + directory)


def put(objects, raw):
    objects[digest(raw)] = raw
    return digest(raw)


def swap(objects, tip, old, raw):
    """Replace one object and correct every pin above it. Return the new tip."""
    del objects[old]
    # First in, first out: an object that changes twice is followed in order.
    queue = deque([(old, put(objects, raw))])
    while queue:
        before, after = queue.popleft()
        tip = after if tip == before else tip
        for pin, other in list(objects.items()):
            if before in other:
                del objects[pin]
                queue.append((pin, put(objects, other.replace(before, after))))
    return tip


def put_map(objects, letter, entries, split=reader.split_level):
    root, chunks = reader.build_map(letter, entries, split)
    objects.update(chunks)
    return root


def put_state(objects, entries):
    return put(objects, obj(reader.STATE, b"".join(
        put_map(objects, letter, entries[letter]) for letter in reader.MAP_LETTERS)))


def loose_use(raw):
    """A Use for the maps, made without checking anything."""
    return reader.Use(int.from_bytes(raw[:8], "little"), int.from_bytes(raw[8:16], "little"),
                      0, 0, None, raw)


def loose_graph(nodes, rows):
    return Graph(nodes, {owner: [loose_use(raw) for raw in row] for owner, row in rows.items()})


def imported(nodes, rows, change=None):
    """Return (objects, tip) with one import commit.

    change(entries) can spoil the four lists of map entries before they are stored.
    """
    objects = {}
    entries = reader.map_entries(loose_graph(nodes, rows))
    if change:
        change(entries)
    state = put_state(objects, entries)
    changes = put(objects, obj(reader.IMPORT, bytes(reader.PIN_SIZE)))
    return objects, put(objects, commit([], state, changes))


def edited(nodes, rows, *items):
    """Return a history: a small import, then a commit with edits and this graph."""
    objects, parent = imported(NODES, ROWS)
    state = put_state(objects, reader.map_entries(loose_graph(nodes, rows)))
    return objects, put(objects, commit([parent], state, put(objects, edits(*items))))


NODES = {1: declaration(), 2: declaration(), 3: declaration()}
ROWS = {1: [use(10, 2), use(11, 3)], 2: [use(12, 1)]}


# ---- Running ----

def outcome(data, segment_pin, tip):
    """Return the reason of the refusal, or None if the reader accepts."""
    try:
        reader.check_history(data, segment_pin, tip)
    except Refused as refusal:
        return str(refusal)
    return None


def judged(data, segment_pin, tip):
    """Like outcome, and keep the case for the Rust code if asked to."""
    reason = outcome(data, segment_pin, tip)
    if EXPORT:
        os.makedirs(EXPORT, exist_ok=True)
        path = os.path.join(EXPORT, f"{len(os.listdir(EXPORT)):04}")
        with open(path, "xb") as file:
            file.write(bytes([reason is None]) + segment_pin + tip + data)
    return reason


class Report:
    """Counts results and remembers what was not as expected."""

    def __init__(self):
        self.groups = Counter()
        self.failures = []

    def refused(self, group, case, reason, expected=""):
        self.groups[group] += 1
        if reason is None or expected not in reason:
            self.failures.append(f"{group}: {case}: expected {expected!r}, got {reason!r}")

    def accepted(self, group, case, reason):
        self.groups[group] += 1
        if reason is not None:
            self.failures.append(f"{group}: {case}: refused: {reason}")

    def same(self, group, case, ours, theirs):
        self.groups[group] += 1
        if ours != theirs:
            self.failures.append(f"{group}: {case} differ")


def flip(data, offset, bit=0):
    damaged = bytearray(data)
    damaged[offset] ^= 1 << bit
    return bytes(damaged)


# ---- Plain damage ----

def places_of(data):
    count = OBJECT_COUNT.unpack_from(data, 8)[0]
    return [reader.DIRECTORY_ENTRY.unpack_from(data, HEADER + ENTRY * index)[1:]
            for index in range(count)]


def flip_offsets(data):
    """Yield (region, offset) for all regions of the file."""
    for offset in range(HEADER):
        yield "header", offset
    for index, (start, length) in enumerate(places_of(data)):
        entry = HEADER + ENTRY * index
        for field in (0, 31, 32, 39, 40, 47):
            yield "directory", entry + field
        for offset in range(start + length, reader.aligned(start + length)):
            yield "padding", offset
        for offset in (start, start + length // 2, start + length - 1):
            yield "object", offset


def check_flips(report, data):
    directory_end = HEADER + ENTRY * len(places_of(data))
    for region, offset in flip_offsets(data):
        damaged = flip(data, offset, offset % 8)
        report.refused(f"flipped bit in {region}", offset, outcome(damaged, SEGMENT_PIN, TIP))
        if offset < directory_end:
            pin = digest(damaged[:directory_end])
            report.refused(f"flipped bit in {region}, segment pin corrected", offset,
                           outcome(damaged, pin, TIP))


def with_length(data):
    return data[:LENGTH_FIELD] + u64(len(data)) + data[LENGTH_FIELD + 8:]


def check_lengths(report, data):
    directory_end = HEADER + ENTRY * len(places_of(data))
    step = len(data) // TRUNCATIONS
    lengths = {*range(HEADER + 2), *range(0, len(data), step), directory_end,
               *range(len(data) - 17, len(data))}
    changed = [("truncated", data[:length]) for length in sorted(lengths)]
    changed += [("extra bytes", data + extra * size)
                for extra in (b"\0", b"x") for size in (1, 7, 8, 48, 4096)]
    for group, damaged in changed:
        report.refused(group, len(damaged), outcome(damaged, SEGMENT_PIN, TIP))
        if len(damaged) >= HEADER:
            damaged = with_length(damaged)
            report.refused(group + ", length and pin corrected", len(damaged),
                           outcome(damaged, digest(damaged[:directory_end]), TIP))


# ---- Correct digests in a wrong segment ----

def check_layout(report):
    objects, tip = imported(NODES, ROWS)
    data, pin = build_segment(objects)
    start, group = HEADER + ENTRY * len(objects), "wrong layout, pins corrected"

    def refuse(case, damaged, expected):
        report.refused(group, case, judged(damaged, digest(damaged[:start]), tip), expected)

    first, second = data[HEADER:HEADER + ENTRY], data[HEADER + ENTRY:HEADER + 2 * ENTRY]
    rest = data[HEADER + 2 * ENTRY:]
    refuse("directory order", data[:HEADER] + second + first + rest, "ascending")
    refuse("object twice", data[:HEADER] + first + first + rest, "ascending")
    refuse("reserved bytes", data[:24] + u64(1) + data[32:], "reserved")
    gap = b"".join(
        reader.DIRECTORY_ENTRY.pack(entry, offset + 8, length)
        for entry, offset, length in reader.DIRECTORY_ENTRY.iter_unpack(data[HEADER:start]))
    refuse("gap", with_length(data[:HEADER] + gap + bytes(8) + data[start:]), "gap")
    report.accepted("valid variants", "small forged import", outcome(data, pin, tip))


# ---- Forged histories ----

def graph_of(objects, pin):
    state = reader.fetch(objects, reader.fetch(objects, pin, reader.COMMIT).state, reader.STATE)
    return state, reader.map_entries(reader.make_graph(
        *(reader.read_map(objects, root, letter) for letter, root in zip("NF", state))))


def forge_root(objects, target, letter, change, split=reader.split_level):
    """Rebuild one map of a commit of the example after changing its entries."""
    objects = dict(objects)
    roots, entries = graph_of(objects, target)
    roots = list(roots)
    change(entries[letter])
    index = reader.MAP_LETTERS.index(letter)
    roots[index] = put_map(objects, letter, entries[letter], split)
    old_state = objects[target][-2 * reader.PIN_SIZE:-reader.PIN_SIZE]
    return objects, swap(objects, TIP, old_state, obj(reader.STATE, b"".join(roots)))


def drop_middle(entries):
    del entries[len(entries) // 2]


def wrong_owner(entries):
    key, owner = entries[-1]
    entries[-1] = key, u64(1 if owner != u64(1) else 2)


def unchanged(_entries):
    pass


def split_early(entries, level):
    """End the first long chunk of the leaves after one entry."""
    pieces = reader.split_level(entries, level)
    if level == 0:
        index = next(i for i, piece in enumerate(pieces) if len(piece) > 2)
        pieces[index:index + 1] = [pieces[index][:1], pieces[index][1:]]
    return pieces


def split_late(entries, level):
    """Join two chunks of the leaves."""
    pieces = reader.split_level(entries, level)
    if level == 0:
        index = next(i for i in range(len(pieces)) if len(pieces[i] + pieces[i + 1]) < 100)
        pieces[index:index + 2] = [pieces[index] + pieces[index + 1]]
    return pieces


def example_forgeries(objects):
    """Yield (case, objects, tip, expected reason), made from the example."""
    for target in reader.history(objects, TIP):
        short = target.hex()[:8]
        for letter in "RE":
            yield (f"missing {letter} entry in {short}",
                   *forge_root(objects, target, letter, drop_middle), f"wrong root of map {letter}")
        yield (f"wrong owner in E in {short}",
               *forge_root(objects, target, "E", wrong_owner), "wrong root of map E")
    for letter in reader.MAP_LETTERS:
        yield (f"early split in {letter}",
               *forge_root(objects, TIP, letter, unchanged, split_early), f"map {letter} built")
        yield (f"late split in {letter}",
               *forge_root(objects, TIP, letter, unchanged, split_late), "goes on after")
    for pin, raw in objects.items():
        kind = chr(raw[4])
        if kind == reader.EDITS and reader.decode_object(raw)[1]:
            forged = dict(objects)
            yield (f"no edits instead of {pin.hex()[:8]}", forged,
                   swap(forged, TIP, pin, edits()), "after the edits")
        if kind in (reader.STATE, reader.IMPORT, reader.EDITS):
            forged = dict(objects)
            del forged[pin]
            yield f"missing {kind}", forged, TIP, "missing"


def leaf(letter, count, widths, bases, columns, values, level=0, encoding=1):
    detail = letter.encode() + bytes([level, encoding])
    return obj(reader.CHUNK, u32(count) + bytes(widths) + b"".join(map(u64, bases))
               + columns + values, detail)


def chunk_forgeries():
    """Yield forgeries of the single N chunk of a small import."""
    raw = declaration()
    longer = declaration("Things")
    size = len(raw)
    column = bytes([0, 1, 2])
    cases = [
        ("key column wider than needed", (3, (2, 0, 0, 0), [1], b"\0\0\1\0\2\0", raw * 3), "shortest"),
        ("base below the smallest key", (3, (1, 0, 0, 0), [0], b"\1\2\3", raw * 3), "shortest"),
        ("ends column for equal lengths",
         (3, (1, 0, 0, 1), [1], column + bytes([size, 2 * size, 3 * size]), raw * 3), "shortest"),
        ("ends column wider than needed",
         (3, (1, 0, 0, 2), [1], column + b"".join(
             end.to_bytes(2, "little") for end in (size, 2 * size, 3 * size + 1)),
          raw * 2 + longer), "shortest"),
        ("ends beyond the values",
         (3, (1, 0, 0, 1), [1], column + bytes([size, 2 * size, 200]), raw * 3), "ends column"),
        ("width for a word that N lacks", (3, (1, 1, 0, 0), [1], column, raw * 3), "shortest"),
        ("width of nine", (3, (9, 0, 0, 0), [1], bytes(27), raw * 3), "wider than a u64"),
        ("keys not ascending", (3, (1, 0, 0, 0), [1], b"\0\2\1", raw * 3), "keys are not"),
        ("key twice", (3, (1, 0, 0, 0), [1], b"\0\1\1", raw * 3), "keys are not"),
        ("key above u64", (3, (1, 0, 0, 0), [2**64 - 2], column, raw * 3), "larger than a u64"),
        ("values cut short", (3, (1, 0, 0, 0), [1], column, raw * 3 + b"x"), "divide"),
        ("129 entries", (129, (1, 0, 0, 0), [1], bytes(range(129)), raw * 129), "too many"),
        ("empty chunk with values", (0, (0, 0, 0, 0), [0], b"", raw), "divide"),
        ("empty chunk with a base", (0, (0, 0, 0, 0), [1], b"", b""), "shortest"),
        ("another encoding", (3, (1, 0, 0, 0), [1], column, raw * 3, 0, 2), "encoding"),
        ("empty chunk above the leaves", (0, (0, 0, 0, 0), [0], b"", b"", 1), "empty chunk"),
    ]
    for case, arguments, expected in cases:
        yield (case, *with_node_chunk(leaf(reader.NODES, *arguments)), expected)
    yield ("F chunk as root of N", *with_node_chunk(leaf("F", 0, (0,) * 4, [0, 0], b"", b"")),
           "another map")
    only_child = leaf(reader.NODES, 3, (1, 0, 0, 0), [1], column, raw * 3)
    for case, last_key, count, expected in (
            ("root above one chunk", 3, 3, "wrong root of map N"),
            ("wrong last key", 4, 3, "last key"), ("wrong leaf count", 3, 4, "number of leaf")):
        parent = leaf(reader.NODES, 1, (0,) * 4, [last_key], b"",
                      digest(only_child) + u64(count), level=1)
        objects, tip = with_node_chunk(parent)
        put(objects, only_child)
        yield case, objects, tip, expected


def with_node_chunk(raw):
    """Return a small import whose state names this chunk as the root of N."""
    objects = {}
    entries = reader.map_entries(loose_graph(NODES, ROWS))
    roots = [put(objects, raw)] + [
        put_map(objects, letter, entries[letter]) for letter in reader.MAP_LETTERS[1:]]
    state = put(objects, obj(reader.STATE, b"".join(roots)))
    changes = put(objects, obj(reader.IMPORT, bytes(reader.PIN_SIZE)))
    return objects, put(objects, commit([], state, changes))


def graph_forgeries():
    """Yield imports whose maps and digests agree but whose graph is wrong."""
    def slot_gap(entries):
        (owner, slot), value = entries["F"][1]
        entries["F"][1] = (owner, slot + 1), value

    def edge_twice(entries):  # E cannot hold both, so it keeps one
        entries["E"] = sorted(dict(entries["E"]).items())

    yield "slot gap", *imported(NODES, ROWS, slot_gap), "gap"
    yield "target does not exist", *imported(NODES, {1: [use(10, 9)]}), "target"
    yield "owner does not exist", *imported(NODES, {9: [use(10, 1)]}), "owner"
    yield "edge twice", *imported(NODES, {1: [use(5, 2)], 2: [use(5, 1)]}, edge_twice), "twice"
    yield "occurrence zero", *imported({0: declaration()}, {}), "occurrence is zero"
    yield "edge zero", *imported(NODES, {1: [use(0, 2)]}), "edge ID is zero"
    for weight in (NAN, INFINITY):
        yield "weight not finite", *imported(NODES, {1: [use(5, 2, weight)]}), "finite"
    false = prop("b", reader.BOOL, b"\0")
    bad_declarations = [
        ("properties in the wrong order", (false, prop("a", 0, b"\0")), "ascending"),
        ("property twice", (false, false), "ascending"),
        ("boolean 2", (prop("b", reader.BOOL, b"\2"),), "boolean"),
        ("property NaN", (prop("b", reader.FLOAT, NAN),), "finite"),
        ("text not UTF-8", (prop("b", reader.TEXT, blob(b"\xff")),), "UTF-8"),
        ("text with a surrogate", (prop("b", reader.TEXT, blob(b"\xed\xa0\x80")),), "UTF-8"),
        ("unknown type", (prop("b", 7, b""),), "type"),
        ("value too short", (prop("b", reader.UINT, b"\0"),), "too early"),
        ("huge blob length", (prop("b", reader.BYTES, u64(2**64 - 1)),), "too early"),
        ("empty property name", (prop("", 0, b"\0"),), "name"),
        ("name with a digit first", (prop("1b", 0, b"\0"),), "name"),
        ("name with a hyphen", (prop("a-b", 0, b"\0"),), "name"),
    ]
    for case, properties, expected in bad_declarations:
        raw = declaration("Thing", *properties)
        yield case, *imported({1: raw}, {}), expected
        yield case + " in a use", *imported(NODES, {1: [use(5, 2, role=raw)]}), expected
    yield "origin zero", *imported({1: declaration(origin=0)}, {}), "origin"
    yield "declaration too long", *imported({1: sized_declaration(65_537)}, {}), "too long"


def sized_declaration(size):
    empty = declaration("Thing", prop("b", reader.BYTES, blob(b"")))
    return declaration("Thing", prop("b", reader.BYTES, blob(bytes(size - len(empty)))))


def edit_forgeries():
    """Yield commits whose maps are right for the graph but whose edits are not."""
    declare = lambda node: u8(0) + u64(node) + blob(declaration())
    remove = lambda node: u8(1) + u64(node)
    insert = lambda owner, slot, raw: u8(2) + u64(owner) + u64(slot) + blob(raw)
    replace = lambda raw: u8(3) + blob(raw)
    remove_use = lambda edge: u8(4) + u64(edge)
    moved = {1: [ROWS[1][0]], 2: ROWS[2] + [ROWS[1][1]]}
    yield ("edge moves to another owner",
           *edited(NODES, moved, remove_use(11), insert(2, 1, use(11, 3))), "another owner")
    yield ("removal of a missing occurrence",
           *edited(NODES, ROWS, remove(9)), "not there")
    yield "removal of a missing use", *edited(NODES, ROWS, remove_use(9)), "not there"
    yield "replacement of a missing use", *edited(NODES, ROWS, replace(use(9, 1))), "not there"
    yield ("insertion after the end",
           *edited(NODES, ROWS, insert(1, 3, use(13, 1))), "after the end")
    without_two = {node: NODES[node] for node in (1, 3)}
    yield ("removal of an occurrence with uses",
           *edited(without_two, {1: [use(11, 3)]}, remove(2), remove_use(10)), "owner")
    yield ("removal of a target",
           *edited({1: NODES[1], 2: NODES[2]}, {}, remove(3)), "target")
    yield "edits that give another state", *edited(NODES, ROWS, declare(4)), "map N after the edits"
    yield "wrong slot order", *edited(
        NODES, {**ROWS, 3: [use(20, 1), use(21, 1)]},
        insert(3, 0, use(20, 1)), insert(3, 0, use(21, 1))), "map F after the edits"
    yield "row of owner zero", *edited(
        NODES, ROWS, u8(5) + u64(0) + u64(0)), "zero"
    yield ("insertion for owner zero that is taken back", *edited(
        NODES, ROWS, insert(0, 0, use(13, 1)), remove_use(13)), "zero")
    yield "unknown edit", *edited(NODES, ROWS, u8(6) + u64(1)), "unknown edit"
    yield "bytes after the edits", *spoil_kind(reader.EDITS, lambda raw: raw + b"\0"), "after the end"


def spoil_kind(kind, change):
    """Change the first object of a kind in a small history with one edit."""
    objects, tip = edited(NODES, {**ROWS, 3: [use(13, 1)]},
                          u8(2) + u64(3) + u64(0) + blob(use(13, 1)))
    pin = next(pin for pin, raw in objects.items() if chr(raw[4]) == kind)
    return objects, swap(objects, tip, pin, change(objects[pin]))


def object_forgeries():
    """Yield histories with wrong objects or wrong links between them."""
    for kind in (reader.COMMIT, reader.STATE, reader.EDITS, reader.IMPORT):
        yield f"bytes after {kind}", *spoil_kind(kind, lambda raw: raw + b"\0"), "after the end"
        yield (f"detail byte in {kind}",
               *spoil_kind(kind, lambda raw: raw[:7] + b"\1" + raw[8:]), "detail")
    yield "wrong magic", *spoil_kind(reader.STATE, lambda raw: b"KTR1" + raw[4:]), "magic"
    yield "unknown kind", *spoil_kind(reader.IMPORT, lambda raw: b"KTR2Z" + raw[5:]), "kind"
    yield "empty object", *spoil_kind(reader.IMPORT, lambda raw: b""), "too early"
    objects, tip = edited(NODES, ROWS)
    parent, content = objects[tip][16:48], objects[tip][48:]
    yield ("same parent twice", objects,
           put(objects, commit([parent, parent], content[:32], content[32:])), "repeated")
    for case, expected, count, repeat in (
            ("parent twice", "repeated", 1, 2), ("17 parents", "too many", 17, 1),
            ("missing parent", "missing", 1, 1), ("import with a parent", "import has", 0, 1)):
        objects, tip = imported(NODES, ROWS)
        content = objects[tip][16:]
        parents = [digest(bytes([index])) for index in range(count)] * repeat or [tip]
        yield (case, objects,
               put(objects, commit(parents, content[:32], content[32:])), expected)


def check_forgeries(report, objects):
    groups = {
        "forged from the example": example_forgeries(objects),
        "forged chunk": chunk_forgeries(),
        "forged graph": graph_forgeries(),
        "forged edits": edit_forgeries(),
        "forged object": object_forgeries(),
    }
    for group, cases in groups.items():
        for case, forged, tip, expected in cases:
            report.refused(group, case, judged(*build_segment(forged), tip), expected)


def check_fuzz(report, objects):
    """Flip bits and correct all digests above. Any clean answer is allowed.

    A changed value can make another valid history, so only a crash is a
    failure here.
    """
    pins = list(objects)
    for index in range(FUZZ_FLIPS):
        pin = pins[index * len(pins) // FUZZ_FLIPS]
        offset = index * 7919 % len(objects[pin])
        forged = dict(objects)
        tip = swap(forged, TIP, pin, flip(objects[pin], offset, index % 8))
        reason = judged(*build_segment(forged), tip)
        report.groups["fuzz, " + ("accepted" if reason is None else "refused")] += 1
        if reason is None:
            print(f"fuzz accepted: {chr(objects[pin][4])} object {pin.hex()[:8]} byte {offset}")


def check_accepted(report, objects):
    group = "valid variants"
    report.accepted(group, "rebuilt example", judged(*build_segment(objects), TIP))
    backwards = build_segment(objects, sorted(objects, reverse=True))
    report.accepted(group, "objects in another order", judged(*backwards, TIP))
    small = [
        ("empty graph", imported({}, {})),
        ("largest declaration", imported({1: sized_declaration(65_536)}, {})),
        ("no edits", edited(NODES, ROWS)),
    ]
    for case, (forged, tip) in small:
        report.accepted(group, case, judged(*build_segment(forged), tip))


def main():
    with open(EXAMPLE, "rb") as file:
        data = file.read()
    report = Report()
    commits = reader.check_history(data, SEGMENT_PIN, TIP)
    lines = [reader.format_commit(*commit).rsplit(" ", 1)[0] for commit in commits]
    report.same("agrees with Rust", "commits", sorted(lines), sorted(COMMIT_LINES))
    listed = pin_in(COMMIT_LINES[LISTED])
    graph = next(graph for pin, _, graph, _ in commits if pin == listed)
    with open(LISTING) as listing:
        report.same("agrees with Rust", "graph", reader.format_graph(graph),
                    listing.read().splitlines())
    objects = reader.check_segment(data, SEGMENT_PIN)
    check_accepted(report, objects)
    report.refused("wrong pins", "segment pin", outcome(data, TIP, TIP), "segment pin")
    report.refused("wrong pins", "tip", outcome(data, SEGMENT_PIN, SEGMENT_PIN), "missing")
    check_flips(report, data)
    check_lengths(report, data)
    check_layout(report)
    check_forgeries(report, objects)
    check_fuzz(report, objects)
    for group, count in report.groups.items():
        print(f"{count:6} {group}")
    print("\n".join(report.failures) or "all as expected")
    return 1 if report.failures else 0


if __name__ == "__main__":
    sys.exit(main())
