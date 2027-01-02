#!/usr/bin/env python3
"""Read whole repositories without the Rust code and compare every state.

Needs a directory that tests/storage_histories.rs filled:

    export KNOTRAIL_REPOSITORIES="$(mktemp -d)"
    cargo test --all-features --test storage_histories
    python3 scripts/check-repositories.py "$KNOTRAIL_REPOSITORIES"

Each repository there has a file that says what the Rust code read, or that it
refused. Some are damaged. This changes nothing but the logs of the databases.
It follows docs/ordered2-format.md and docs/dense-format.md and nothing else.
"""

import contextlib
import functools
import hashlib
import sqlite3
import struct
import sys
from collections import Counter
from pathlib import Path

import dense_reader as dense
import ordered2_reader as reader
from ordered2_reader import Refused, require

DATABASE = "graph"
REFUSED = "refused\n"
APPLICATION = 0x4B54524C
FORMAT = 2
COMPLETE = 1
PART = 4032
# Names of the features that this reader understands.
KNOWN = {"dense": 1, "places": 1, "changes": 1, "lists": 1, "no-incoming": 1, "no-owners": 1}
# Those that say which map a repository leaves out.
WITHOUT = {"no-incoming": "R", "no-owners": "E"}
# The lists that have a sum. The last one is there with the feature of that name.
SUMS = {
    "heads": ("knotrail_head", "branch, tip, commits"),
    "notes": ("knotrail_note", "sequence, kind, pin"),
    "sessions": ("knotrail_session", "id, name, format, digest"),
}


def encode(row):
    """The bytes of some columns, as a digest takes them."""
    parts = []
    for value in row:
        if isinstance(value, int):
            parts.append(struct.pack("<q", value))
        else:
            value = value.encode() if isinstance(value, str) else value
            parts.append(struct.pack("<Q", len(value)) + value)
    return b"".join(parts)


def digest(table, row):
    return hashlib.sha256(encode((table,)) + row).digest()


def check_seal(tables):
    """Compare what the repository says about itself with its digest."""
    rows = tables.execute("SELECT format, lineage, copy, state, digest FROM knotrail_meta")
    (*own, said), = rows
    covered = encode(own)
    for listed in (
        "SELECT part, rows, sum FROM knotrail_sum ORDER BY part",
        "SELECT name, version, need FROM knotrail_feature ORDER BY name",
        "SELECT pin, length, objects FROM knotrail_pack ORDER BY pin",
    ):
        rows = tables.execute(listed).fetchall()
        covered += struct.pack("<Q", len(rows)) + b"".join(map(encode, rows))
    require(digest("knotrail_meta", covered) == said, "a damaged repository")


def check_lists(tables):
    """Compare every list with its sum."""
    kept = {part: (rows, total) for part, rows, total in
            tables.execute("SELECT part, rows, sum FROM knotrail_sum")}
    has_sessions, = tables.execute(
        "SELECT count(*) FROM knotrail_feature WHERE name='sessions'").fetchone()
    require(set(kept) == set(list(SUMS)[:2 + has_sessions]), "other lists than there should be")
    for part, (rows, total) in kept.items():
        table, columns = SUMS[part]
        rows_there = tables.execute(f"SELECT {columns} FROM {table} NOT INDEXED").fetchall()
        keys = [row[0] for row in rows_there]
        require(keys == sorted(set(keys)), f"a list of {part} that is out of order")
        found = [digest(table, encode(row)) for row in rows_there]
        words = zip(*(struct.unpack("<4Q", each) for each in found)) if found else [(0,)] * 4
        added = struct.pack("<4Q", *(sum(word) % 2**64 for word in words))
        require((len(found), added) == (rows, total), f"a damaged list of {part}")
    for branch, tip, commits, said in tables.execute(
            "SELECT branch, tip, commits, digest FROM knotrail_head"):
        row = encode((branch, tip, commits))
        require(digest("knotrail_head", row) == said, "a damaged branch")


def identity(tables):
    """The copy number of a repository that this reader may read."""
    (application,), = tables.execute("PRAGMA application_id")
    require(application == APPLICATION, "a database of another program")
    formats = [number for number, in tables.execute("SELECT format FROM knotrail_meta")]
    require(formats == [FORMAT], "another format")
    check_seal(tables)
    (copy, state), = tables.execute("SELECT copy, state FROM knotrail_meta")
    require(state == COMPLETE, "unfinished")
    for name, version, need in tables.execute("SELECT name, version, need FROM knotrail_feature"):
        known = version <= KNOWN.get(name, -1)
        require(known or need in ("write", "none"), f"the feature {name} is needed to read")
    check_lists(tables)
    return copy


def check_parts(tables):
    """The parts have to be exactly those of the segments, in the order of their numbers."""
    listed = tables.execute("SELECT part, length FROM knotrail_segment NOT INDEXED")
    ranges = [range(first, first + -(-length // PART)) for first, length in listed]
    expected = [number for each in sorted(ranges, key=lambda each: each.start) for number in each]
    there = [number for number, in tables.execute("SELECT part FROM knotrail_part NOT INDEXED")]
    require(there == expected, "other parts than those of the segments")


def in_database(tables):
    """Every segment in the database, put together from its parts."""
    rows = "SELECT pin, length, objects, part FROM knotrail_segment ORDER BY sequence"
    for pin, length, objects, first in tables.execute(rows).fetchall():
        data = b""
        for number in range(first, first + -(-length // PART)):
            found = tables.execute("SELECT data FROM knotrail_part WHERE part=?", (number,))
            part, = found.fetchone() or (b"",)
            require(len(part) == min(PART, length - len(data)), "a part of another length")
            data += part
        yield data, pin, length, objects


def in_files(database, copy, tables):
    for pin, length, objects in tables.execute("SELECT pin, length, objects FROM knotrail_pack"):
        name = f"{database.name}.{copy[:8].hex()}.{pin.hex()}.pack"
        yield database.with_name(name).read_bytes(), pin, length, objects


def has_feature(tables, name):
    there = tables.execute("SELECT need FROM knotrail_feature WHERE name=?", (name,)).fetchall()
    return there == [("read",)]


def check_pack(tables, data, pin):
    """A pack can have the dense form, which a segment in the database never has."""
    if not dense.is_dense(data):
        return reader.check_segment(data, pin)
    require(has_feature(tables, "dense"), "a dense pack without its feature")
    if data.startswith(dense.PLACED_MAGIC):
        require(has_feature(tables, "places"), "a table of places without its feature")
    return dense.check_pack(data, pin)


def read_repository(database):
    """Return ({branch: tip}, {pin: (Commit, Graph)}, short lists) after a complete check."""
    with contextlib.closing(sqlite3.connect(database)) as tables:
        copy = identity(tables)
        check_parts(tables)
        objects, changed, lists = {}, [], 0
        packs = in_files(database, copy, tables), functools.partial(check_pack, tables)
        segments = in_database(tables), reader.check_segment
        for source, check in packs, segments:
            for data, pin, length, count in source:
                require(len(data) == length, "a segment of another length")
                if data.startswith((dense.CHANGED_MAGIC, dense.LISTS_MAGIC)):
                    require(has_feature(tables, "changes"), "changes without their feature")
                    digests, bodies = dense.check_changed(data, pin)
                    require(len(digests) == count, "another number of objects")
                    found = sum(kind == dense.LIST for kind, _ in bodies)
                    require(not found or has_feature(tables, "lists"), "lists without their feature")
                    lists += found
                    changed.append((digests, bodies))
                    continue
                found = check(data, pin)
                require(len(found) == count, "another number of objects")
                objects.update(found)
        dense.resolve(changed, objects)
        rows = tables.execute("SELECT branch, tip, commits FROM knotrail_head").fetchall()
        features = tables.execute("SELECT name FROM knotrail_feature").fetchall()
    left_out = "".join(WITHOUT.get(name, "") for name, in features)
    heads = {branch: tip for branch, tip, _ in rows}
    graphs, commits = {}, {}
    for _, tip, count in rows:
        history = reader.history(objects, tip)
        require(len(history) == count, "another number of commits")
        for pin, commit in history.items():
            if pin not in commits:
                graphs[pin], _ = reader.check_commit(objects, commit, graphs, left_out)
                commits[pin] = commit, graphs[pin]
    return heads, commits, lists


def spell_out(heads, commits):
    lines = [f"head {branch} {heads[branch].hex()}" for branch in sorted(heads)]
    for pin in sorted(commits):
        commit, graph = commits[pin]
        lines.append(" ".join(["commit", pin.hex(), *(parent.hex() for parent in commit.parents)]))
        lines += reader.format_graph(graph)
    # Without a branch there is nothing to say.
    return "".join(f"{line}\n" for line in lines)


def judge(database):
    """Return what this reader says about a repository, and how many short lists it has."""
    try:
        heads, commits, lists = read_repository(database)
        return spell_out(heads, commits), lists
    except (Refused, OSError, sqlite3.DatabaseError):
        return REFUSED, 0


def main():
    require(len(sys.argv) == 2, "one directory is needed")
    counts, differ = Counter(), []
    for expected in sorted(Path(sys.argv[1]).glob("*/expected")):
        said = expected.read_text()
        found, lists = judge(expected.with_name(DATABASE))
        if found != said:
            differ.append(expected.parent.name)
        counts["repositories"] += 1
        counts["refused by both"] += found == said == REFUSED
        counts["states read by both"] += found.count("\ncommit ") if found == said else 0
        counts["lists of edits without their records"] += lists
    print(*(f"{count:6} {what}" for what, count in counts.items()), sep="\n")
    print("\n".join(f"differs: {name}" for name in differ) or "all as expected")
    # An empty directory shows nothing.
    return 1 if differ or not counts["refused by both"] or not counts["states read by both"] else 0


if __name__ == "__main__":
    sys.exit(main())