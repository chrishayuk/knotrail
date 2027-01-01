#!/usr/bin/env python3
"""Independent reader and complete checker for ordered2 segments.

Written from docs/ordered2-format.md alone, without looking at the Rust code,
and kept apart from it. Change it only where that page changes.
"""

import argparse
import functools
import hashlib
import struct
import sys
from collections import namedtuple

U8, U32, U64 = 1, 4, 8
U64_MAX = 2**64 - 1
PIN_SIZE = 32
ALIGNMENT = 8

SEGMENT_MAGIC = b"KTSEG003"
SEGMENT_HEADER = struct.Struct("<8sQQQ")
DIRECTORY_ENTRY = struct.Struct("<32sQQ")

OBJECT_MAGIC = b"KTR2"
OBJECT_HEADER_SIZE = 8
COMMIT, STATE, EDITS, IMPORT, CHUNK = "C", "S", "X", "I", "T"
NO_DETAIL = bytes(3)
MAX_PARENTS = 16

NODES, ROWS, REVERSE, EDGES = "N", "F", "R", "E"
MAP_LETTERS = NODES + ROWS + REVERSE + EDGES
KEY_WORDS = {NODES: 1, ROWS: 2, REVERSE: 3, EDGES: 1}
MAX_KEY_WORDS = 3
COLUMNS = MAX_KEY_WORDS + 1

CHUNK_ENCODING = 1
MAX_CHUNK_ENTRIES = 128
BOUNDARY_MASK = 0b11111
CHILD_VALUE = struct.Struct("<32sQ")

MAX_DECLARATION = 65_536
EXPONENT_MASK = 0x7FF0000000000000
NAME_START = frozenset(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_")
NAME_REST = NAME_START | frozenset(b"0123456789")
BOOL, INT, UINT, FLOAT, TEXT, BYTES, RESOURCE = range(7)
TYPE_NAMES = ("bool", "int", "uint", "float", "text", "bytes", "resource")

DECLARE, REMOVE_NODE, INSERT_USE, REPLACE_USE, REMOVE_USE, SET_ROW = range(6)

Commit = namedtuple("Commit", "parents state changes")
Chunk = namedtuple("Chunk", "letter level entries")  # entries: [(key, value)]
Declaration = namedtuple("Declaration", "origin name properties")
Use = namedtuple("Use", "edge target weight port declaration raw")
Graph = namedtuple("Graph", "nodes rows")  # {id: raw}, {owner: [Use]}


class Refused(Exception):
    """The input is something that the specification does not allow."""


def require(condition, reason):
    if not condition:
        raise Refused(reason)


class Cursor:
    """Reads fields one after the other and never past the end."""

    def __init__(self, data, offset=0):
        self.data = data
        self.offset = offset

    def take(self, size):
        end = self.offset + size
        require(end <= len(self.data), "content ends too early")
        piece = self.data[self.offset:end]
        self.offset = end
        return piece

    def number(self, size=U64):
        return int.from_bytes(self.take(size), "little")

    def pin(self):
        return self.take(PIN_SIZE)

    def blob(self):
        return self.take(self.number())

    def name(self):
        raw = self.take(self.number(U8))
        require(raw and raw[0] in NAME_START and NAME_REST.issuperset(raw), "invalid name")
        return raw.decode("ascii")

    def float_bits(self):
        bits = self.number()
        require(bits & EXPONENT_MASK != EXPONENT_MASK, "float is not finite")
        return bits

    def at_end(self):
        return self.offset == len(self.data)

    def finish(self, what):
        require(self.at_end(), f"bytes after the end of {what}")


# ---- Segments ----

def digest(data):
    return hashlib.sha256(data).digest()


def aligned(offset):
    return -(-offset // ALIGNMENT) * ALIGNMENT


def check_segment(data, expected_pin):
    """Return {pin: object bytes} after checking every byte of the segment."""
    require(len(data) >= SEGMENT_HEADER.size, "segment is shorter than its header")
    magic, count, length, zero = SEGMENT_HEADER.unpack_from(data)
    require(magic == SEGMENT_MAGIC, "wrong segment magic")
    require(length == len(data), "wrong segment length")
    require(zero == 0, "reserved header bytes are not zero")
    directory_end = SEGMENT_HEADER.size + count * DIRECTORY_ENTRY.size
    require(directory_end <= len(data), "directory is longer than the segment")
    require(digest(data[:directory_end]) == expected_pin, "wrong segment pin")
    directory = list(DIRECTORY_ENTRY.iter_unpack(data[SEGMENT_HEADER.size:directory_end]))
    pins = [pin for pin, _, _ in directory]
    require(all(a < b for a, b in zip(pins, pins[1:])), "directory is not in ascending order")
    return read_objects(data, directory, directory_end)


def read_objects(data, directory, position):
    objects = {}
    for pin, offset, length in sorted(directory, key=lambda entry: entry[1:]):
        require(offset == position, "gap or overlap between objects")
        end = offset + length
        position = aligned(end)
        require(position <= len(data), "object runs past the end of the segment")
        require(not any(data[end:position]), "filling is not zero")
        objects[pin] = data[offset:end]
        require(digest(objects[pin]) == pin, "wrong object digest")
    require(position == len(data), "bytes after the last object")
    return objects


# ---- Declarations and uses ----

def decode_value(cursor, kind):
    if kind == BOOL:
        value = cursor.number(U8)
        require(value <= 1, "boolean is not 0 or 1")
        return bool(value)
    if kind == INT:
        return int.from_bytes(cursor.take(U64), "little", signed=True)
    if kind == UINT:
        return cursor.number()
    if kind == FLOAT:
        return cursor.float_bits()
    if kind == TEXT:
        raw = cursor.blob()
        try:
            raw.decode("utf-8")
        except UnicodeDecodeError:
            raise Refused("text is not UTF-8") from None
        return raw
    if kind == BYTES:
        return cursor.blob()
    require(kind == RESOURCE, "unknown property type")
    return cursor.pin(), cursor.number()


@functools.lru_cache(maxsize=None)
def decode_declaration(raw):
    require(len(raw) <= MAX_DECLARATION, "declaration is too long")
    cursor = Cursor(raw)
    origin = cursor.number()
    require(origin != 0, "origin is zero")
    label = cursor.name()
    properties = []
    while not cursor.at_end():
        name = cursor.name()
        require(not properties or properties[-1][0] < name, "property names are not ascending")
        kind = cursor.number(U8)
        properties.append((name, kind, decode_value(cursor, kind)))
    return Declaration(origin, label, tuple(properties))


@functools.lru_cache(maxsize=None)
def decode_use(raw):
    cursor = Cursor(raw)
    edge, target = cursor.number(), cursor.number()
    require(edge != 0, "edge ID is zero")
    weight, port = cursor.float_bits(), cursor.number(U32)
    return Use(edge, target, weight, port, decode_declaration(raw[cursor.offset:]), raw)


# ---- Chunks ----

def mix(h):
    h = (h + 0x9E3779B97F4A7C15) & U64_MAX
    h = ((h ^ (h >> 30)) * 0xBF58476D1CE4E5B9) & U64_MAX
    h = ((h ^ (h >> 27)) * 0x94D049BB133111EB) & U64_MAX
    return h ^ (h >> 31)


@functools.lru_cache(maxsize=None)
def is_boundary(key, level):
    """Whether the hash rule ends a chunk after this key."""
    h = level + 1
    for word in key + (0,) * (MAX_KEY_WORDS - len(key)):
        h = mix(h ^ word)
    return h & BOUNDARY_MASK == 0


def width_of(number):
    return (number.bit_length() + 7) // 8


def encode_column(numbers, width):
    return b"".join(number.to_bytes(width, "little") for number in numbers)


def ends_of(values):
    ends, position = [], 0
    for value in values:
        position += len(value)
        ends.append(position)
    return ends


def encode_chunk(letter, level, entries):
    require(level < 256, "tree is too high")
    keys = [key for key, _ in entries]
    values = [value for _, value in entries]
    words = list(zip(*keys)) or [(0,)] * KEY_WORDS[letter]
    bases = [min(word) for word in words]
    widths = [width_of(max(word) - base) for word, base in zip(words, bases)]
    widths += [0] * (MAX_KEY_WORDS - len(widths))
    ends = ends_of(values)
    if len(set(map(len, values))) <= 1:
        ends = []  # equal lengths need no column
    widths.append(width_of(ends[-1]) if ends else 0)
    columns = [
        encode_column([number - base for number in word], width)
        for word, base, width in zip(words, bases, widths)
    ] if entries else []
    return b"".join([
        OBJECT_MAGIC, CHUNK.encode(), letter.encode(), bytes([level, CHUNK_ENCODING]),
        len(entries).to_bytes(U32, "little"), bytes(widths),
        encode_column(bases, U64), *columns, encode_column(ends, widths[-1]), *values,
    ])


def split_level(entries, level):
    """Cut the ordered entries of one level into the entries of its chunks."""
    pieces, piece = [], []
    for entry in entries:
        piece.append(entry)
        if len(piece) == MAX_CHUNK_ENTRIES or is_boundary(entry[0], level):
            pieces.append(piece)
            piece = []
    if piece or not pieces:
        pieces.append(piece)
    return pieces


def build_map(letter, entries, split=split_level):
    """Return the root pin and {pin: chunk bytes} of a map with ordered entries."""
    chunks, level = {}, 0
    counts = [1] * len(entries)
    while True:
        parents, parent_counts, start = [], [], 0
        for piece in split(entries, level):
            raw = encode_chunk(letter, level, piece)
            pin = digest(raw)
            chunks[pin] = raw
            total = sum(counts[start:start + len(piece)])
            start += len(piece)
            parents.append((piece[-1][0] if piece else None, CHILD_VALUE.pack(pin, total)))
            parent_counts.append(total)
        if len(parents) == 1:
            return pin, chunks
        entries, counts, level = parents, parent_counts, level + 1


def decode_columns(cursor, count, widths, word_count):
    bases = [cursor.number() for _ in range(word_count)]
    columns = [[cursor.number(width) for _ in range(count)] for width in widths[:word_count]]
    for base, column in zip(bases, columns):
        require(base + max(column, default=0) <= U64_MAX, "key is larger than a u64")
    keys = list(zip(*([base + n for n in column] for base, column in zip(bases, columns))))
    return keys, [cursor.number(widths[-1]) for _ in range(count)]


def split_values(raw, count, ends, ends_width):
    if ends_width == 0:
        size, rest = divmod(len(raw), count) if count else (0, len(raw))
        require(rest == 0, "values do not divide evenly")
        ends = [size * (index + 1) for index in range(count)]
    require(all(a <= b for a, b in zip(ends, ends[1:])), "ends column goes down")
    require((ends[-1] if ends else 0) == len(raw), "ends column does not match the values")
    return [raw[start:end] for start, end in zip([0] + ends, ends)]


def decode_chunk(raw, detail):
    letter, level, encoding = chr(detail[0]), detail[1], detail[2]
    require(letter in MAP_LETTERS, "unknown map")
    require(encoding == CHUNK_ENCODING, "unknown chunk encoding")
    cursor = Cursor(raw, OBJECT_HEADER_SIZE)
    count = cursor.number(U32)
    require(count <= MAX_CHUNK_ENTRIES, "too many entries in a chunk")
    require(count > 0 or level == 0, "empty chunk above the leaves")
    widths = cursor.take(COLUMNS)
    require(max(widths) <= U64, "column is wider than a u64")
    keys, ends = decode_columns(cursor, count, widths, KEY_WORDS[letter])
    values = split_values(raw[cursor.offset:], count, ends, widths[-1])
    entries = list(zip(keys, values))
    require(all(a < b for a, b in zip(keys, keys[1:])), "keys are not ascending")
    require(encode_chunk(letter, level, entries) == raw, "chunk is not in its shortest form")
    require(not any(is_boundary(key, level) for key in keys[:-1]), "chunk goes on after its end")
    for key, value in entries:
        check_entry(letter, level, key, value)
    return Chunk(letter, level, entries)


def check_entry(letter, level, key, value):
    if level > 0:
        require(len(value) == CHILD_VALUE.size, "wrong length of a child entry")
    elif letter == NODES:
        require(key[0] != 0, "occurrence is zero")
        decode_declaration(value)
    elif letter == ROWS:
        decode_use(value)
    else:
        size = U64 if letter == EDGES else 0
        require(len(value) == size, "wrong value length in R or E")


# ---- Other objects ----

def decode_commit(cursor):
    count = cursor.number()
    require(count <= MAX_PARENTS, "too many parents")
    parents = [cursor.pin() for _ in range(count)]
    require(len(set(parents)) == count, "a parent is repeated")
    return Commit(parents, cursor.pin(), cursor.pin())


def decode_edit(cursor):
    kind = cursor.number(U8)
    require(kind <= SET_ROW, "unknown edit")
    if kind == REPLACE_USE:
        return kind, decode_use(cursor.blob())
    subject = cursor.number()  # an occurrence, except in REMOVE_USE
    require(subject != 0, "edit of occurrence or edge zero")
    if kind == DECLARE:
        raw = cursor.blob()
        decode_declaration(raw)
        return kind, subject, raw
    if kind == INSERT_USE:
        return kind, subject, cursor.number(), decode_use(cursor.blob())
    if kind == SET_ROW:
        return kind, subject, [decode_use(cursor.blob()) for _ in range(cursor.number())]
    return kind, subject


@functools.lru_cache(maxsize=None)
def decode_object(raw):
    """Return (kind, content) of any object, checked as far as it can be alone."""
    cursor = Cursor(raw)
    require(cursor.take(len(OBJECT_MAGIC)) == OBJECT_MAGIC, "wrong object magic")
    kind, detail = chr(cursor.number(U8)), cursor.take(len(NO_DETAIL))
    if kind == CHUNK:
        return kind, decode_chunk(raw, detail)
    require(detail == NO_DETAIL, "detail bytes are not zero")
    if kind == COMMIT:
        content = decode_commit(cursor)
    elif kind == STATE:
        content = tuple(cursor.pin() for _ in MAP_LETTERS)
    elif kind == EDITS:
        content = [decode_edit(cursor) for _ in range(cursor.number())]
    else:
        require(kind == IMPORT, "unknown object kind")
        content = cursor.pin()
    cursor.finish("an object")
    return kind, content


def fetch(objects, pin, *kinds):
    require(pin in objects, "object is missing: " + pin.hex())
    kind, content = decode_object(objects[pin])
    require(kind in kinds, "object has the wrong kind: " + pin.hex())
    return content


# ---- Maps and graphs ----

def read_map(objects, pin, letter, level=None):
    """Return the leaf entries below a chunk. level is None for a root."""
    chunk = fetch(objects, pin, CHUNK)
    require(chunk.letter == letter, "chunk belongs to another map")
    require(level in (None, chunk.level), "chunk has the wrong level")
    require(level is None or chunk.entries, "empty chunk below another")
    if chunk.level == 0:
        return chunk.entries
    leaves = []
    for last_key, value in chunk.entries:
        child, count = CHILD_VALUE.unpack(value)
        below = read_map(objects, child, letter, chunk.level - 1)
        require(below[-1][0] == last_key, "wrong last key of a child chunk")
        require(len(below) == count, "wrong number of leaf entries")
        leaves += below
    return leaves


def make_graph(node_entries, row_entries):
    nodes = {key[0]: value for key, value in node_entries}
    rows = {}
    for (owner, slot), value in row_entries:
        row = rows.setdefault(owner, [])
        require(slot == len(row), "slots have a gap")
        row.append(decode_use(value))
    return Graph(nodes, rows)


def owners_by_edge(graph):
    return {use.edge: owner for owner, row in graph.rows.items() for use in row}


def check_graph(graph):
    require(0 not in graph.nodes, "occurrence is zero")
    for owner, row in graph.rows.items():
        require(owner in graph.nodes, "owner does not exist")
        require(all(use.target in graph.nodes for use in row), "target does not exist")
    require(len(owners_by_edge(graph)) == count_uses(graph), "edge ID is used twice")


def count_uses(graph):
    return sum(map(len, graph.rows.values()))


def map_entries(graph):
    """Return the ordered entries of N, F, R and E."""
    uses = [
        (owner, slot, use)
        for owner, row in sorted(graph.rows.items()) for slot, use in enumerate(row)
    ]
    return {
        NODES: [((node,), raw) for node, raw in sorted(graph.nodes.items())],
        ROWS: [((owner, slot), use.raw) for owner, slot, use in uses],
        REVERSE: sorted(((use.target, owner, use.edge), b"") for owner, _, use in uses),
        EDGES: sorted(((use.edge,), owner.to_bytes(U64, "little")) for owner, _, use in uses),
    }


def state_roots(graph):
    entries = map_entries(graph)
    return [build_map(letter, entries[letter])[0] for letter in MAP_LETTERS]


def require_roots(graph, expected, where):
    for letter, built, root in zip(MAP_LETTERS, state_roots(graph), expected):
        require(built == root, f"wrong root of map {letter} {where}")


# ---- Edits ----

def find_use(graph, edge):
    """Return the row and slot of a use, the lowest if its ID is there twice."""
    for _, row in sorted(graph.rows.items()):
        for slot, use in enumerate(row):
            if use.edge == edge:
                return row, slot
    raise Refused("edit of a use that is not there")


def apply_edit(graph, kind, *content):
    if kind == DECLARE:
        occurrence, raw = content
        graph.nodes[occurrence] = raw
    elif kind == REMOVE_NODE:
        # The row stays, so an owner that keeps its uses is refused later.
        require(content[0] in graph.nodes, "removal of an occurrence that is not there")
        del graph.nodes[content[0]]
    elif kind == INSERT_USE:
        owner, slot, use = content
        row = graph.rows.setdefault(owner, [])
        require(slot <= len(row), "insertion after the end of a row")
        row.insert(slot, use)
    elif kind == REPLACE_USE:
        row, slot = find_use(graph, content[0].edge)
        row[slot] = content[0]
    elif kind == REMOVE_USE:
        row, slot = find_use(graph, content[0])
        del row[slot]
    else:
        owner, uses = content
        graph.rows[owner] = list(uses)


def apply_edits(parent, edits):
    """Return the checked graph that the edits make from the parent."""
    graph = Graph(dict(parent.nodes), {owner: list(row) for owner, row in parent.rows.items()})
    for edit in edits:
        apply_edit(graph, *edit)
    for owner in [owner for owner, row in graph.rows.items() if not row]:
        del graph.rows[owner]
    check_graph(graph)
    before = owners_by_edge(parent)
    for edge, owner in owners_by_edge(graph).items():
        require(before.get(edge, owner) == owner, "edge ID has another owner than in the parent")
    return graph


# ---- History ----

def history(objects, tip):
    """Return {pin: Commit} for the tip and its ancestors, parents first."""
    done, waiting = {}, [tip]
    while waiting:
        pin = waiting[-1]
        commit = fetch(objects, pin, COMMIT)
        missing = [parent for parent in commit.parents if parent not in done]
        if missing:
            waiting += reversed(missing)
        else:
            done[pin] = commit
            waiting.pop()
    return done


def read_state(objects, pin, left_out=""):
    roots = fetch(objects, pin, STATE)
    # R and E could be computed, but their chunks have to be there too, unless the
    # repository says that it leaves them out.
    there = [(letter, root) for letter, root in zip(MAP_LETTERS, roots) if letter not in left_out]
    entries = [read_map(objects, root, letter) for letter, root in there]
    graph = make_graph(*entries[:2])
    check_graph(graph)
    require_roots(graph, roots, "built from N and F")
    return graph, roots


def check_commit(objects, commit, graphs, left_out=""):
    """Return the graph of a commit and its edits, or None for an import."""
    graph, roots = read_state(objects, commit.state, left_out)
    changes = fetch(objects, commit.changes, EDITS, IMPORT)
    if decode_object(objects[commit.changes])[0] == IMPORT:
        require(not commit.parents, "import has a parent")
        return graph, None
    parent = graphs[commit.parents[0]] if commit.parents else Graph({}, {})
    require_roots(apply_edits(parent, changes), roots, "after the edits")
    return graph, changes


def check_history(data, segment_pin, tip):
    """Do the complete check. Return [(pin, Commit, Graph, edits or None)]."""
    objects = check_segment(data, segment_pin)
    graphs, result = {}, []
    for pin, commit in history(objects, tip).items():
        graphs[pin], edits = check_commit(objects, commit, graphs)
        result.append((pin, commit, graphs[pin], edits))
    return result


# ---- Command line ----

def format_value(kind, value):
    if kind == BOOL:
        return str(value).lower()
    if kind == FLOAT:
        return f"{value:016x}"
    if kind in (TEXT, BYTES):
        return value.hex()
    if kind == RESOURCE:
        return f"{value[0].hex()} {value[1]}"
    return str(value)


def format_properties(declaration):
    return [
        f"  {name} {TYPE_NAMES[kind]} {format_value(kind, value)}"
        for name, kind, value in declaration.properties
    ]


def format_graph(graph):
    lines = []
    for node, raw in sorted(graph.nodes.items()):
        node_declaration = decode_declaration(raw)
        lines.append(f"node {node} {node_declaration.origin} {node_declaration.name}")
        lines += format_properties(node_declaration)
        for slot, use in enumerate(graph.rows.get(node, [])):
            declaration = use.declaration
            lines.append(
                f"use {slot} {use.edge} {use.target} {use.port} {use.weight:016x} "
                f"{declaration.origin} {declaration.name}"
            )
            lines += format_properties(declaration)
    return lines


def format_commit(pin, commit, graph, edits):
    changes = "import" if edits is None else f"edits={len(edits)}"
    return (f"commit {pin.hex()} parents={len(commit.parents)} "
            f"occurrences={len(graph.nodes)} uses={count_uses(graph)} {changes}")


def parse_pin(text):
    try:
        pin = bytes.fromhex(text)
    except ValueError:
        pin = b""
    if len(pin) != PIN_SIZE:
        raise argparse.ArgumentTypeError("a pin is 64 hexadecimal digits")
    return pin


def main():
    parser = argparse.ArgumentParser(description="Check an ordered2 segment completely.")
    parser.add_argument("segment")
    parser.add_argument("segment_pin", type=parse_pin)
    parser.add_argument("tip", type=parse_pin)
    parser.add_argument("--list", type=parse_pin, metavar="COMMIT", dest="listed")
    arguments = parser.parse_args()
    try:
        with open(arguments.segment, "rb") as file:
            commits = check_history(file.read(), arguments.segment_pin, arguments.tip)
        if arguments.listed is None:
            lines = [format_commit(*commit) for commit in commits]
        else:
            graphs = {pin: graph for pin, _, graph, _ in commits}
            require(arguments.listed in graphs, "listed commit is not in the history")
            lines = format_graph(graphs[arguments.listed])
    except (Refused, OSError) as error:
        print(f"refused: {error}", file=sys.stderr)
        return 1
    print("\n".join(lines))
    return 0


if __name__ == "__main__":
    sys.exit(main())
