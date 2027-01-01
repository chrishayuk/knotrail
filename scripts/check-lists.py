#!/usr/bin/env python3
"""Make short lists of edits again without the Rust code, and try damaged ones.

    python3 scripts/check-lists.py

It follows docs/dense-format.md and docs/ordered2-format.md and nothing else. Each
whole list is written here twice: as the steps of a body of the kind 64, and as the
edits that have to come out. Then every bit of the body is flipped, and it is cut at
every length. Each of these has to be refused, or give a list with another digest.
"""

import sys
from collections import Counter

import dense_reader as dense
import ordered2_reader as reader
from ordered2_reader import Refused, digest
from dense_reader import u64

HIGHEST = reader.U64_MAX
OCCURRENCES = [*range(1, 400), HIGHEST]  # enough for chunks above the leaves
OWNER, ROW = 7, 5  # the occurrence with uses, and how many
OTHER_DIGEST = "wrong object digest"


# ---- A small graph ----

def declaration(origin):
    return u64(origin) + dense.named(b"Thing")


def use(edge, target=1):
    return dense.USE_HEAD.pack(edge, target, 0, 0) + declaration(edge)


NODES = {number: declaration(number) for number in OCCURRENCES}
USES = [use(100 + slot) for slot in range(ROW)]


def put(objects, raw):
    objects[digest(raw)] = raw
    return digest(raw)


def small_graph():
    """Return ({digest: object}, digest of the state)."""
    graph = reader.Graph(NODES, {OWNER: [reader.decode_use(raw) for raw in USES]})
    objects, roots = {}, []
    for letter, entries in reader.map_entries(graph).items():
        root, chunks = reader.build_map(letter, entries)
        objects.update(chunks)
        roots.append(root)
    return objects, put(objects, reader.OBJECT_MAGIC + b"S" + bytes(3) + b"".join(roots))


# ---- Steps and edits ----

def var(number):
    groups = []
    while number >= dense.VAR_MORE:
        groups.append(number % dense.VAR_MORE | dense.VAR_MORE)
        number >>= dense.VAR_BITS
    return bytes([*groups, number])


def fold(distance):
    return 2 * distance if distance >= 0 else -2 * distance - 1


def far(distance):
    return var(fold(distance))


def record(raw):
    return var(len(raw)) + raw


def group(kind, *steps):
    return var(10 * len(steps) + kind) + b"".join(steps)


def blob(raw):
    return u64(len(raw)) + raw


def edit(kind, *parts):
    return bytes([kind]) + b"".join(part if isinstance(part, bytes) else u64(part) for part in parts)


def whole_lists():
    """Yield (name, groups, edits). Together they have steps of every kind."""
    yield "no edits", [], []
    yield "records of its own", [
        group(0, far(3) + record(declaration(9)), far(-4) + record(declaration(8))),
        group(1, far(3)),
        group(2, far(5) + var(300) + record(use(50))),
        group(3, record(use(101, 2))),
        group(4, far(104), far(-1)),
        group(5, far(0) + var(2) + record(use(60)) + record(use(61)), far(1) + var(0)),
    ], [
        # The second id is 3 - 4, which wraps around.
        edit(0, 3, blob(declaration(9))), edit(0, HIGHEST, blob(declaration(8))),
        edit(1, 2), edit(2, 7, 300, blob(use(50))), edit(3, blob(use(101, 2))),
        edit(4, 104), edit(4, 103),
        edit(5, 7, 2, blob(use(60)), blob(use(61))), edit(5, 8, 0),
    ]
    yield "records of the graph", [
        group(6, far(200), far(-201), far(3)),
        group(7, far(5) + var(1) + far(2), far(0) + var(4) + far(-4)),
        group(8, far(0) + var(4)),
    ], [
        *(edit(0, number, blob(NODES[number])) for number in (200, HIGHEST, 2)),
        edit(2, OWNER, 1, blob(USES[3])), edit(2, OWNER, 4, blob(USES[0])),
        edit(3, blob(USES[4])),
    ]
    yield "a row of the graph", [
        group(9, far(OWNER) + var(3)), group(4, far(103)), group(7, far(0) + var(3) + far(1)),
    ], [
        edit(5, OWNER, 3, *map(blob, USES[:3])), edit(4, 103), edit(2, OWNER, 3, blob(USES[4])),
    ]


def wrong_lists(start):
    """Yield (name, body, reason). start is what names the state."""
    def body(count, *groups):
        return start + var(count) + b"".join(groups)

    known, slot = group(6, far(3)), group(8, far(OWNER) + var(1))
    row = group(9, far(0) + var(2))
    there, twice = "record that the graph does not have", "asked for twice"
    count, short = "wrong number of edits", "fewer edits"
    yield "occurrence that is not there", body(1, group(6, far(400))), there
    yield "occurrence zero", body(1, group(6, far(0))), there
    yield "slot that is not there", body(1, group(8, far(OWNER) + var(ROW))), there
    yield "slot before the first", body(1, group(7, far(OWNER) + var(0) + far(-1))), there
    yield "row without uses", body(1, group(8, far(OWNER + 1) + var(0))), there
    yield "row that is too long", body(1, group(9, far(OWNER) + var(ROW + 1))), there
    yield "row of no uses", body(1, group(9, far(OWNER) + var(0))), "without uses"
    yield "row of endless uses", body(1, group(9, far(OWNER) + var(HIGHEST))), there
    yield "occurrence twice", body(2, known, group(6, far(0))), twice
    yield "slot twice", body(2, slot, group(8, far(0) + var(1))), twice
    yield "slot and its row", body(2, slot, row), twice
    yield "moved slot twice", body(2, slot, group(7, far(0) + var(0) + far(1))), twice
    yield "group of no edits", body(1, known, group(6)), count
    yield "only a group of no edits", body(0, group(6)), count
    yield "more edits than it says", body(1, group(6, far(3), far(1))), count
    yield "another group than it says", body(1, known, group(1, far(1))), count
    yield "fewer edits than it says", body(2, known), short
    yield "no edits but a number", body(1), short
    yield "a byte too many", body(1, known, b"\0"), count
    yield "record that is cut", body(1, group(3, record(use(50))[:-1])), "too early"
    yield "no steps", start, "too early"
    yield "less than a name", start[:-1], "too early"
    yield "var that is too long", body(1, b"\x80" * 10), "too many bytes"
    yield "var that is too large", body(1, b"\xff" * 9 + b"\x02"), "larger than a u64"
    yield "state that is not there", bytes(len(start)) + var(0), "state that is not there"


# ---- Running ----

def outcome(objects, pin, body, kind=dense.LIST):
    """What the reader makes of a segment with this body: an object, or why it refuses."""
    found = dict(objects)
    try:
        dense.resolve([([pin], [(kind, body)])], found)
    except Refused as refusal:
        return str(refusal)
    return found[pin]


def damaged(body):
    """Yield (what was done, body) for each bit and each length."""
    for place in range(len(body) * 8):
        changed = bytearray(body)
        changed[place // 8] ^= 1 << place % 8
        yield "flipped bit", bytes(changed)
    for length in range(len(body)):
        yield "cut list", body[:length]


def check_whole(objects, state, counts, failures):
    """Every list has to come out as it was written, and no damaged one as another."""
    for name, groups, edits in whole_lists():
        body = state[:dense.NAME_SIZE] + var(len(edits)) + b"".join(groups)
        right = reader.OBJECT_MAGIC + b"X" + bytes(3) + u64(len(edits)) + b"".join(edits)
        counts["whole lists"] += 1
        if outcome(objects, digest(right), body) != right:
            failures.append(f"{name}: not made again")
        for what, changed in damaged(body):
            found = outcome(objects, digest(right), changed)
            if isinstance(found, bytes):
                failures.append(f"{name}: {what} taken as right: {changed.hex()}")
            said = "with another digest" if found == OTHER_DIGEST else "refused before that"
            counts[f"{what} {said}"] += 1


def check_wrong(objects, state, counts, failures):
    cases = [(*case, dense.LIST) for case in wrong_lists(state[:dense.NAME_SIZE])]
    chunk = next(pin for pin, raw in objects.items() if raw[4:5] == reader.CHUNK.encode())
    empty = var(0)
    cases.append(("chunk as its state", chunk[:dense.NAME_SIZE] + empty, "wrong kind", dense.LIST))
    for kind in (dense.LIST + 1, dense.LIST + 16, 2 * dense.LIST):
        cases.append((f"kind {kind}", state[:dense.NAME_SIZE] + empty, "unknown kind", kind))
    for name, body, expected, kind in cases:
        found = outcome(objects, bytes(reader.PIN_SIZE), body, kind)
        counts["wrong lists refused"] += 1
        if isinstance(found, bytes) or expected not in found:
            failures.append(f"{name}: expected {expected!r}, got {found!r}")


def main():
    objects, state = small_graph()
    counts, failures = Counter(), []
    check_whole(objects, state, counts, failures)
    check_wrong(objects, state, counts, failures)
    print(*(f"{count:6} {what}" for what, count in counts.items()), sep="\n")
    print("\n".join(failures) or "all as expected")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
