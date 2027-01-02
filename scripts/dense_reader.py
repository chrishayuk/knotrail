"""Independent reader and complete checker for packs in the dense form.

Written from docs/dense-format.md alone, without looking at the Rust code,
and kept apart from it. Change it only where that page changes. The bytes of
chunks come from ordered2_reader.py, which follows docs/ordered2-format.md.
"""

import struct
from collections import namedtuple

from ordered2_reader import (
    BOOL, CHILD_VALUE, CHUNK, DECLARE, EDGES, EDITS, FLOAT, INSERT_USE, INT, KEY_WORDS, MAP_LETTERS,
    MAX_CHUNK_ENTRIES, NO_DETAIL, NODES, OBJECT_MAGIC, PIN_SIZE, REMOVE_NODE, REMOVE_USE, REPLACE_USE,
    RESOURCE, REVERSE, ROWS, SET_ROW, STATE, U8, U32, U64, U64_MAX, Cursor, Refused, digest,
    decode_chunk, encode_chunk, fetch, require,
)

DENSE_MAGIC = b"KTSEG004"
# Objects, blocks, position of the first digest, length of the file, magic.
FOOT = struct.Struct("<QQQQ8s")
# The same with a table of places, which also says how many places and where it begins.
PLACED_MAGIC = b"KTSEG007"
PLACED_FOOT = struct.Struct("<QQQQQQ8s")
SECTION_PLACES = 128
SECTION_HEAD = struct.Struct("<QQB")
BLOCK_ENTRY = struct.Struct("<QQ")

AS_THEY_ARE, CHUNKS, CHANGES = 0, 1, 2
MAX_CHANGES_IN_BLOCK = 64
MAX_DEPTH = 8
TAKE, PASS, CHANGE, ADD, LINK = STEP_KINDS = range(5)

CHANGED_MAGIC = b"KTSEG005"
# Instead of it if there is a list of edits. Then the directory ends with a digest of the bodies.
LISTS_MAGIC = b"KTSEG006"
CHANGED_HEAD = struct.Struct("<8sII")
CHANGED_ENTRY = struct.Struct("<32sIB")
NAME_SIZE = 16
MAX_STEP_VALUES = 128 * (72 << 10)
CHUNK_START = OBJECT_MAGIC + CHUNK.encode()
MAP_SHIFT = 4
# The kind of a body that is a list of edits. Its steps have the numbers of the edits
# from 0 to 5, and then those of edits whose records are in a graph.
LIST = 64
DECLARE_KNOWN, INSERT_KNOWN, REPLACE_KNOWN, SET_KNOWN_ROW = range(SET_ROW + 1, SET_ROW + 5)
LIST_KINDS = range(SET_KNOWN_ROW + 1)
LIST_START = OBJECT_MAGIC + EDITS.encode() + NO_DETAIL
MAX_OBJECTS_IN_BLOCK = 4_096
MAX_CHUNKS_IN_BLOCK = 256
MAX_ENTRIES_IN_BLOCK = 256
MAX_ROOM = 18_948_096
# A property takes at least this much of the room, which limits their number.
ROOM_PER_PROPERTY = 4

VAR_BITS = 7
VAR_MORE = 1 << VAR_BITS
MAX_VAR_SIZE = 10
MAX_WIDTH = 64
BITS_PER_BYTE = 8

NEAR, STEPS, VARS, TABLE, PLACED, SOME_PLACED = range(6)
FIRST_BESIDE = 8
SHIFTS = 4
MAX_TABLE = 16

COMMON_FLAG = 128
RESOURCE_SIZE = 40
# In front of the origin of a use: edge, target, weight and port.
USE_HEAD = struct.Struct("<QQQI")

# blocks: [(first object, position)], places: the values of the table of places, or None.
Directory = namedtuple("Directory", "digests blocks end places")
Property = namedtuple("Property", "name kind common")


# ---- Numbers ----

def wrap(number):
    return number & U64_MAX


def unfold(number):
    """The distance that a folded number stands for."""
    return -(number + 1 >> 1) if number & 1 else number >> 1


def read_bits(cursor, count, width):
    """bits(n, w). Eight numbers always fill whole bytes, so they are read together."""
    raw = cursor.take(-(-count * width // BITS_PER_BYTE))
    if width == 0:
        return [0] * count
    mask, numbers = (1 << width) - 1, []
    for start in range(0, len(raw), width):
        group = int.from_bytes(raw[start:start + width], "little")
        numbers += [group >> place * width & mask for place in range(BITS_PER_BYTE)]
    return numbers[:count]


class Fields(Cursor):
    """Reads the numbers and columns of a block one after the other. `places` is the table of
    places of its pack, or None if it has none."""

    def __init__(self, data, offset=0, places=None):
        super().__init__(data, offset)
        self.places = places

    def var(self):
        number = 0
        for place in range(MAX_VAR_SIZE):
            byte = self.number(U8)
            number |= (byte & ~VAR_MORE) << place * VAR_BITS
            if not byte & VAR_MORE:
                require(number <= U64_MAX, "var is larger than a u64")
                return number
        raise Refused("var has too many bytes")

    def near(self, count):
        least, width = self.var(), self.number(U8)
        require(width <= MAX_WIDTH, "numbers are wider than a u64")
        return [wrap(least + number) for number in read_bits(self, count, width)]

    def column(self, count, *others, outer=True):
        """column(count; others). The caller has to limit the count. An inner column of the
        forms 4 and 5 has one of the forms 0 to 3."""
        if count == 0:
            return []
        form = self.number(U8)
        require(outer or form <= TABLE, "a column of places in another one")
        if form in (PLACED, SOME_PLACED):
            require(self.places is not None, "places in a pack without a table of them")
            which = self.column(count, outer=False)
            if form == PLACED:
                return [self.place(place) for place in which]
            others = iter(self.column(which.count(0), outer=False))
            return [self.place(place - 1) if place else next(others) for place in which]
        if form == NEAR:
            return self.near(count)
        if form == STEPS:
            numbers = [self.var()]
            for step in self.near(count - 1):
                numbers.append(wrap(numbers[-1] + unfold(step)))
            return numbers
        if form == VARS:
            return [self.var() for _ in range(count)]
        if form == TABLE:
            return self.table(count)
        require(form >= FIRST_BESIDE, "unknown form of a column")
        other, shift = divmod(form - FIRST_BESIDE, SHIFTS)
        require(other < len(others), "column refers to one that is not there")
        distances = self.near(count)
        return [wrap((number << shift) + unfold(distance))
                for number, distance in zip(others[other], distances)]

    def place(self, place):
        require(place < len(self.places), "a place that the table does not have")
        return self.places[place]

    def table(self, count):
        size = self.number(U8)
        require(1 <= size <= MAX_TABLE, "wrong size of a table")
        table = [self.var() for _ in range(size)]
        places = read_bits(self, count, (size - 1).bit_length())
        require(max(places) < size, "place outside of the table")
        return [table[place] for place in places]

    def pieces(self, lengths):
        """One piece of bytes for each length."""
        require(sum(lengths) <= len(self.data) - self.offset, "content ends too early")
        return [self.take(length) for length in lengths]


# ---- The file ----

def is_dense(data):
    return data[:len(DENSE_MAGIC)] in (DENSE_MAGIC, PLACED_MAGIC)


def directory_start(data):
    """Where the directory begins, as the foot says, without any check."""
    foot = PLACED_FOOT if data.endswith(PLACED_MAGIC) else FOOT
    return foot.unpack_from(data, len(data) - foot.size)[2]


def check_directory(data, expected_pin):
    """Check everything from the first digest to the end of the file."""
    magic = data[:len(DENSE_MAGIC)]
    require(magic in (DENSE_MAGIC, PLACED_MAGIC), "wrong magic at the start of a pack")
    foot = PLACED_FOOT if magic == PLACED_MAGIC else FOOT
    require(len(data) >= len(magic) + foot.size, "pack is shorter than its magic and foot")
    fields = foot.unpack_from(data, len(data) - foot.size)
    if magic == PLACED_MAGIC:
        count, block_count, end, place_count, table_at, length, last = fields
    else:
        (count, block_count, end, length, last), place_count, table_at = fields, 0, None
    require(last == magic, "wrong magic at the end of a pack")
    require(length == len(data), "wrong length of a pack")
    size = count * (PIN_SIZE + U32) + block_count * BLOCK_ENTRY.size
    require(end >= len(DENSE_MAGIC), "wrong size of the directory")
    if table_at is None:
        require(end + size + foot.size == length, "wrong size of the directory")
    else:
        require(end + size == table_at and table_at <= length - foot.size,
                "wrong size of the directory")
    require(digest(data[end:]) == expected_pin, "wrong pin of a pack")
    places = None
    if table_at is not None:
        places = read_places(data[table_at:length - foot.size], place_count)

    cursor = Cursor(data, end)
    digests = [cursor.pin() for _ in range(count)]
    order = [cursor.number(U32) for _ in range(count)]
    blocks = [BLOCK_ENTRY.unpack(cursor.take(BLOCK_ENTRY.size)) for _ in range(block_count)]
    require(all(number < count for number in order), "number of an object that is not there")
    # Strictly ascending digests also show that no number and no digest is there twice.
    ordered = [digests[number] for number in order]
    require(all(a < b for a, b in zip(ordered, ordered[1:])), "digests are not ascending")
    check_blocks(blocks, count, end)
    return Directory(digests, blocks, end, places)


def read_places(raw, count):
    """The values of a table of places with so many, which has to end with these bytes."""
    require(count >= 1, "a table without places")
    sections = -(-count // SECTION_PLACES)
    heads_size = sections * SECTION_HEAD.size
    require(heads_size <= len(raw), "a table shorter than its sections")
    bits, places, at = Cursor(raw, heads_size), [], 0
    for section in range(sections):
        base, begins, width = SECTION_HEAD.unpack_from(raw, section * SECTION_HEAD.size)
        require(width <= MAX_WIDTH, "places are wider than a u64")
        require(begins == at, "a section of places begins elsewhere")
        length = min(SECTION_PLACES, count - section * SECTION_PLACES)
        distances = read_bits(bits, length, width)
        at += -(-length * width // BITS_PER_BYTE)
        for distance in distances:
            require(base + distance <= U64_MAX, "a place beyond 64 bits")
            places.append(base + distance)
    bits.finish("a table of places")
    return places


def check_blocks(blocks, count, end):
    start = (0, len(DENSE_MAGIC))
    if not blocks:
        require((count, end) == start, "objects or bytes without a block")
        return
    require(blocks[0] == start, "wrong start of the first block")
    limits = blocks + [(count, end)]
    require(all(a[0] < b[0] and a[1] < b[1] for a, b in zip(limits, limits[1:])),
            "blocks are not ascending")


def check_pack(data, expected_pin):
    """Return {digest: object bytes} after making and checking every object."""
    directory = check_directory(data, expected_pin)
    objects, depths = {}, [0] * len(directory.digests)
    limits = directory.blocks + [(len(directory.digests), directory.end)]
    for (first, start), (after, end) in zip(limits, limits[1:]):
        raw = data[start:end]
        if raw[0] == CHANGES:
            check_changes(raw, first, after - first, directory.digests, objects, depths)
            continue
        made = read_block(raw, after - first, directory.digests, directory.places)
        for pin, raw in zip(directory.digests[first:after], made):
            require(digest(raw) == pin, "wrong object digest")
            objects[pin] = raw
    return objects


# ---- Blocks ----

def read_block(raw, count, digests, places=None):
    """The bytes of the objects of one block, which has to have as many as count."""
    cursor = Fields(raw, places=places)
    kind = cursor.number(U8)
    require(kind in (AS_THEY_ARE, CHUNKS), "unknown kind of block")
    if kind == AS_THEY_ARE:
        found = cursor.var()
        require(found <= MAX_OBJECTS_IN_BLOCK, "too many objects in a block")
        require(found == count, "block has another number of objects")
        made = cursor.pieces([cursor.var() for _ in range(count)])
    else:
        made = read_chunks(cursor, count, digests)
    cursor.finish("a block")
    return made


def check_changes(raw, first, count, digests, objects, depths):
    """Add the objects of a block of changes, each made from one with a lower number."""
    cursor = Fields(raw)
    cursor.take(U8)
    cursor.take(U8)
    found = cursor.var()
    require(found <= MAX_CHANGES_IN_BLOCK, "too many changes in a block")
    require(found == count, "block has another number of changes")
    sizes = [(cursor.var(), cursor.var()) for _ in range(count)]
    for number, (back, size) in enumerate(sizes, first):
        require(1 <= back <= number, "base that is not before its change")
        base = number - back
        depths[number] = depths[base] + 1
        require(depths[number] <= MAX_DEPTH, "chain that is too long")
        made = apply_steps(objects[digests[base]], cursor.take(size), digests)
        require(digest(made) == digests[number], "wrong object digest")
        objects[digests[number]] = made
    cursor.finish("a block")


def apply_steps(raw, steps, digests):
    """The chunk that these steps make of another one."""
    require(raw[:5] == CHUNK_START, "base that is no chunk")
    old = decode_chunk(raw, raw[5:8])
    cursor, rest = Fields(steps), iter(old.entries)
    entries, last = [], (0,) * KEY_WORDS[old.letter]
    while not cursor.at_end():
        count, kind = divmod(cursor.var(), len(STEP_KINDS))
        require(1 <= count <= MAX_CHUNK_ENTRIES, "wrong number of steps")
        for _ in range(count):
            if kind == ADD:
                last = tuple(wrap(word + unfold(cursor.var())) for word in last)
                entries.append((last, cursor.take(cursor.var())))
                continue
            key, value = next(rest, (None, None))
            require(key is not None, "step beyond the base")
            if kind == PASS:
                continue
            last = key
            if kind == CHANGE:
                start, end = cursor.var(), cursor.var()
                require(start + end <= len(value), "more than the old value")
                middle = cursor.take(cursor.var())
                value = value[:start] + middle + value[len(value) - end:]
            elif kind == LINK:
                require(old.level > 0, "child below the leaves")
                child = cursor.var()
                require(child <= len(digests), "child that is not there")
                pin = digests[child - 1] if child else cursor.pin()
                below = wrap(CHILD_VALUE.unpack(value)[1] + unfold(cursor.var()))
                value = CHILD_VALUE.pack(pin, below)
            entries.append((key, value))
    require(len(entries) <= MAX_CHUNK_ENTRIES, "too many entries in a chunk")
    require(sum(len(value) for _, value in entries) <= MAX_STEP_VALUES, "values are too long")
    return encode_chunk(old.letter, old.level, entries)


# ---- Segments with changes ----

def check_changed(data, expected_pin):
    """Return ([digest], [(kind, body)]) of a segment whose objects can rest on others."""
    require(len(data) >= CHANGED_HEAD.size, "segment is shorter than its header")
    magic, count, length = CHANGED_HEAD.unpack_from(data)
    require(magic in (CHANGED_MAGIC, LISTS_MAGIC), "wrong segment magic")
    has_lists = magic == LISTS_MAGIC
    require(length == len(data), "wrong segment length")
    end = CHANGED_HEAD.size + count * CHANGED_ENTRY.size
    start = end + (PIN_SIZE if has_lists else 0)
    require(start <= length, "directory is longer than the segment")
    require(digest(data[:start]) == expected_pin, "wrong segment pin")
    require(not has_lists or digest(data[start:]) == data[end:start], "wrong digest of the bodies")
    directory = list(CHANGED_ENTRY.iter_unpack(data[CHANGED_HEAD.size:end]))
    require(has_lists or all(kind != LIST for _, _, kind in directory),
            "list of edits in a segment of changes")
    digests = [pin for pin, _, _ in directory]
    require(all(a < b for a, b in zip(digests, digests[1:])), "digests are not ascending")
    limits = [at for _, at, _ in directory] + [length]
    require(limits[0] == start and all(a <= b for a, b in zip(limits, limits[1:])),
            "gap or overlap between objects")
    bodies = [data[a:b] for a, b in zip(limits, limits[1:])]
    return digests, [(kind, body) for (_, _, kind), body in zip(directory, bodies)]


def resolve(segments, objects):
    """Add all objects of segments with changes to those of the whole repository."""
    waiting, lists = [[] for _ in range(MAX_DEPTH + 1)], []
    for digests, bodies in segments:
        for pin, (kind, body) in zip(digests, bodies):
            if kind == LIST:
                lists.append((pin, body))
                continue
            depth, place = kind % (1 << MAP_SHIFT), kind >> MAP_SHIFT
            require(depth <= MAX_DEPTH and place < len(MAP_LETTERS), "unknown kind of object")
            require(depth or not place, "unknown kind of object")
            waiting[depth].append((pin, body, digests, MAP_LETTERS[place]))
    for pin, body, *_ in waiting[0]:
        require(digest(body) == pin, "wrong object digest")
        objects[pin] = body
    names = {pin[:NAME_SIZE]: pin for pin in objects}
    for level in waiting[1:]:
        made = {}
        for pin, body, digests, letter in level:
            require(len(body) >= NAME_SIZE, "change without a base")
            base = names.get(body[:NAME_SIZE])
            require(base is not None, "base that is not there")
            require(objects[base][5:6] == letter.encode(), "base of another map")
            made[pin] = apply_steps(objects[base], body[NAME_SIZE:], digests)
            require(digest(made[pin]) == pin, "wrong object digest")
        objects.update(made)
        names.update((pin[:NAME_SIZE], pin) for pin in made)
    # No change rests on a list, but a list can ask any chunk that a change gave.
    for pin, body in lists:
        made = make_list(body, names, objects)
        require(digest(made) == pin, "wrong object digest")
        objects[pin] = made


# ---- Lists of edits ----

class Known:
    """The records of a graph. Each can be asked for once."""

    def __init__(self, objects, state):
        self.objects, self.asked = objects, set()
        self.roots = dict(zip(MAP_LETTERS, fetch(objects, state, STATE)))

    def record(self, letter, *key):
        """Read only the chunks that lead to this key, since others may be lost."""
        require((letter, key) not in self.asked, "record that is asked for twice")
        self.asked.add((letter, key))
        pin, level = self.roots[letter], None
        while level != 0:
            chunk = fetch(self.objects, pin, CHUNK)
            require(chunk.letter == letter, "chunk belongs to another map")
            require(level in (None, chunk.level + 1), "chunk has the wrong level")
            level = chunk.level
            last, value = next((each for each in chunk.entries if each[0] >= key), (None, None))
            require(last is not None, "record that the graph does not have")
            pin = value[:PIN_SIZE]
        require(last == key, "record that the graph does not have")
        return value


class ListSteps(Fields):
    """Reads the steps of a list. An id and a use are distances from those before."""

    last_id = last_use = 0

    def id(self):
        self.last_id = wrap(self.last_id + unfold(self.var()))
        return self.last_id

    def use(self):
        self.last_use = wrap(self.last_use + unfold(self.var()))
        return self.last_use

    def record(self):
        return self.take(self.var())


def make_list(body, names, objects):
    """The bytes of the list of edits that such a body stands for."""
    steps = ListSteps(body)
    state = names.get(steps.take(NAME_SIZE))
    require(state is not None, "state that is not there")
    known, count = Known(objects, state), steps.var()
    left, edits = count, []
    while not steps.at_end():
        number, kind = divmod(steps.var(), len(LIST_KINDS))
        require(1 <= number <= left, "wrong number of edits")
        left -= number
        edits += [make_edit(steps, kind, known) for _ in range(number)]
    require(left == 0, "fewer edits than the list says")
    return LIST_START + u64(count) + b"".join(edits)


def make_edit(steps, kind, known):
    """The bytes of the next edit, as docs/ordered2-format.md has them."""
    if kind == REPLACE_USE:
        return edit(REPLACE_USE, [], [steps.record()])
    if kind == REMOVE_USE:
        return edit(REMOVE_USE, [steps.use()])
    subject = steps.id()
    if kind == DECLARE:
        return edit(DECLARE, [subject], [steps.record()])
    if kind == REMOVE_NODE:
        return edit(REMOVE_NODE, [subject])
    if kind == DECLARE_KNOWN:
        return edit(DECLARE, [subject], [known.record(NODES, subject)])
    number = steps.var()  # a slot, or how many uses a row has
    if kind == INSERT_USE:
        return edit(INSERT_USE, [subject, number], [steps.record()])
    if kind == SET_ROW:
        return edit(SET_ROW, [subject, number], [steps.record() for _ in range(number)])
    if kind == INSERT_KNOWN:
        slot = wrap(number + unfold(steps.var()))
        return edit(INSERT_USE, [subject, number], [known.record(ROWS, subject, slot)])
    if kind == REPLACE_KNOWN:
        return edit(REPLACE_USE, [], [known.record(ROWS, subject, number)])
    require(number >= 1, "known row without uses")
    uses = [known.record(ROWS, subject, slot) for slot in range(number)]
    return edit(SET_ROW, [subject, number], uses)


def edit(kind, numbers, records=()):
    blobs = [u64(len(raw)) + raw for raw in records]
    return b"".join([bytes([kind]), *map(u64, numbers), *blobs])


# ---- Chunks ----


def read_chunks(cursor, count, digests):
    letter, level = chr(cursor.number(U8)), cursor.number(U8)
    require(letter in MAP_LETTERS, "unknown map")
    found, room = cursor.var(), cursor.var()
    require(found <= MAX_CHUNKS_IN_BLOCK, "too many chunks in a block")
    require(found == count, "block has another number of chunks")
    require(room <= MAX_ROOM, "too much room for a block")
    sizes = cursor.column(count)
    require(max(sizes) <= MAX_CHUNK_ENTRIES, "too many entries in a chunk")
    total = sum(sizes)
    require(1 <= total <= MAX_ENTRIES_IN_BLOCK, "wrong number of entries in a block")
    if level > 0:
        entries = read_links(cursor, letter, total, digests)
    else:
        entries = LEAVES[letter](cursor, total, room)
    require(sum(len(value) for _, value in entries) <= room, "values are longer than the room")

    made, start = [], 0
    for size in sizes:
        made.append(encode_chunk(letter, level, entries[start:start + size]))
        start += size
    require(sum(map(len, made)) <= room, "objects are longer than the room")
    return made


def read_links(cursor, letter, count, digests):
    """The entries above the leaves."""
    keys = list(zip(*[cursor.column(count) for _ in range(KEY_WORDS[letter])]))
    counts, children = cursor.column(count), cursor.column(count)
    require(max(children) <= len(digests), "child that is not in the pack")
    pins = [digests[child - 1] if child else cursor.pin() for child in children]
    return [(key, CHILD_VALUE.pack(pin, below)) for key, pin, below in zip(keys, pins, counts)]


def read_reverse(cursor, count, _room):
    owners = cursor.column(count)
    targets = cursor.column(count, owners)
    edges = cursor.column(count, owners, targets)
    return [(key, b"") for key in zip(targets, owners, edges)]


def read_edges(cursor, count, _room):
    owners = cursor.column(count)
    edges = cursor.column(count, owners)
    return [((edge,), owner.to_bytes(U64, "little")) for edge, owner in zip(edges, owners)]


def read_nodes(cursor, count, room):
    keys = cursor.column(count)
    values = read_records(cursor, keys, room, uses=False)
    return [((key,), value) for key, value in zip(keys, values)]


def read_rows(cursor, count, room):
    runs = cursor.var()
    require(runs <= count, "more runs than entries")
    owners, slots, lengths = (cursor.column(runs) for _ in range(3))
    require(sum(lengths) == count, "runs have another number of keys")
    keys = [(owner, wrap(slot + place))
            for owner, slot, length in zip(owners, slots, lengths) for place in range(length)]
    values = read_records(cursor, [owner for owner, _ in keys], room, uses=True)
    return list(zip(keys, values))


LEAVES = {NODES: read_nodes, ROWS: read_rows, REVERSE: read_reverse, EDGES: read_edges}


# ---- Records ----

class Room:
    """What the values of a block may still take. Asked before they are made."""

    def __init__(self, size):
        self.left = size

    def use(self, size):
        self.left -= size
        require(self.left >= 0, "values are longer than the room")


def u64(number):
    return number.to_bytes(U64, "little")


def named(name):
    return bytes([len(name)]) + name


def one_of(items, place, what):
    require(place < len(items), what + " that is not there")
    return items[place]


def read_records(cursor, keys, size, uses):
    """The values of the leaves of N, or of F with uses."""
    name_count = cursor.var()
    require(name_count <= size, "too many names")
    names = [cursor.take(cursor.number(U8)) for _ in range(name_count)]
    labels = cursor.column(len(keys))
    room, values = Room(size), [None] * len(keys)
    for label in sorted(set(labels)):
        name = one_of(names, label, "label")
        places = [place for place, other in enumerate(labels) if other == label]
        group_keys = [keys[place] for place in places]
        group = read_group(cursor, group_keys, name, names, size, room, uses)
        for place, value in zip(places, group):
            values[place] = value
    return values


def read_group(cursor, keys, label, names, size, room, uses):
    count = len(keys)
    origins = cursor.column(count, keys)
    heads = read_use_heads(cursor, keys) if uses else [b""] * count
    room.use(sum(map(len, heads)) + count * len(u64(0) + named(label)))
    described = read_properties(cursor, names, size)

    # For each record {place among the described properties: name, type and value}.
    found = [{} for _ in keys]
    for place, each in enumerate(described):
        if each.common:
            for record, value in zip(found, common_values(cursor, count, each, room)):
                record[place] = value
    if not all(each.common for each in described):
        rare = [place for place, each in enumerate(described) if not each.common]
        read_rare(cursor, found, described, rare, size, room)
    return [
        head + u64(origin) + named(label) + b"".join(record[place] for place in sorted(record))
        for head, origin, record in zip(heads, origins, found)
    ]


def read_use_heads(cursor, keys):
    count = len(keys)
    targets = cursor.column(count, keys)
    edges = cursor.column(count, keys, targets)
    weights, ports = cursor.column(count), cursor.column(count)
    require(max(ports).bit_length() <= U32 * BITS_PER_BYTE, "port is larger than a u32")
    return [USE_HEAD.pack(*use) for use in zip(edges, targets, weights, ports)]


def read_properties(cursor, names, size):
    count = cursor.var()
    require(count <= size // ROOM_PER_PROPERTY, "too many properties")
    described = []
    for _ in range(count):
        name = one_of(names, cursor.var(), "name")
        flags = cursor.number(U8)
        kind = flags & ~COMMON_FLAG
        require(kind <= RESOURCE, "unknown property type")
        described.append(Property(name, kind, bool(flags & COMMON_FLAG)))
    return described


def number_value(kind, number):
    if kind == BOOL:
        return bytes([number & 0xFF])
    return u64(wrap(unfold(number)) if kind == INT else number)


def bytes_value(kind, raw):
    if kind == RESOURCE:
        require(len(raw) == RESOURCE_SIZE, "wrong length of a resource")
        return raw
    return u64(len(raw)) + raw


def value_size(kind, length):
    """How long a value is in a declaration."""
    if kind <= FLOAT:
        return U8 if kind == BOOL else U64
    return length if kind == RESOURCE else U64 + length


def front(each):
    """What a declaration has before the value of a property."""
    return named(each.name) + bytes([each.kind])


def common_values(cursor, count, each, room):
    room.use(count * len(front(each)))
    if each.kind <= FLOAT:
        room.use(count * value_size(each.kind, 0))
        values = [number_value(each.kind, number) for number in cursor.column(count)]
    else:
        lengths = [RESOURCE_SIZE] * count if each.kind == RESOURCE else cursor.column(count)
        room.use(sum(value_size(each.kind, length) for length in lengths))
        values = [bytes_value(each.kind, raw) for raw in cursor.pieces(lengths)]
    return [front(each) + value for value in values]


def read_rare(cursor, found, described, rare, size, room):
    """Add the rare properties to what each record has."""
    counts = cursor.column(len(found))
    # None can be there twice, so this limits the sum by what the block describes.
    require(max(counts) <= len(rare), "more rare properties than there are")
    total = sum(counts)
    require(total <= size // ROOM_PER_PROPERTY, "too many rare properties")
    listed = [one_of(rare, place, "rare property") for place in cursor.column(total)]
    kinds = [described[place].kind for place in listed]
    room.use(sum(len(front(described[place])) for place in listed))
    numbers = iter(cursor.column(sum(kind <= FLOAT for kind in kinds)))
    lengths = cursor.column(sum(kind > FLOAT for kind in kinds))
    pieces = iter(cursor.pieces(lengths))
    values = [number_value(kind, next(numbers)) if kind <= FLOAT
              else bytes_value(kind, next(pieces)) for kind in kinds]
    room.use(sum(map(len, values)))

    start = 0
    for record, count in zip(found, counts):
        places = listed[start:start + count]
        require(all(a < b for a, b in zip(places, places[1:])), "rare properties out of order")
        for place, value in zip(places, values[start:start + count]):
            record[place] = front(described[place]) + value
        start += count
