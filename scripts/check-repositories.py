#!/usr/bin/env python3
"""Read whole repositories without the Rust code and compare every state.

Needs a directory that tests/storage_histories.rs filled:

    export KNOTRAIL_REPOSITORIES="$(mktemp -d)"
    cargo test --all-features --test storage_histories
    python3 scripts/check-repositories.py "$KNOTRAIL_REPOSITORIES"

Each repository there has a file that says what the Rust code read, or that it
refused. Some are damaged. This changes nothing but the logs of the databases.
It follows docs/ordered2-format.md and nothing else.
"""

import contextlib
import sqlite3
import struct
import sys
from collections import Counter
from pathlib import Path

import ordered2_reader as reader
from ordered2_reader import Refused, require

DATABASE = "graph"
REFUSED = "refused\n"
APPLICATION = 0x4B54524C
FORMAT = 1
COMPLETE = 1
PART = 4032
# Names of the features that this reader understands.
KNOWN = {}


def identity(tables):
    """The copy number of a repository that this reader may read."""
    (application,), = tables.execute("PRAGMA application_id")
    require(application == APPLICATION, "a database of another program")
    formats = [number for number, in tables.execute("SELECT format FROM knotrail_meta")]
    require(formats == [FORMAT], "another format")
    (copy, state), = tables.execute("SELECT copy, state FROM knotrail_meta")
    require(state == COMPLETE, "unfinished")
    for name, version, need in tables.execute("SELECT name, version, need FROM knotrail_feature"):
        known = version <= KNOWN.get(name, -1)
        require(known or need in ("write", "none"), f"the feature {name} is needed to read")
    return copy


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


def read_repository(database):
    """Return ({branch: tip}, {pin: (Commit, Graph)}) after a complete check."""
    with contextlib.closing(sqlite3.connect(database)) as tables:
        copy = identity(tables)
        objects = {}
        for source in in_files(database, copy, tables), in_database(tables):
            for data, pin, length, count in source:
                require(len(data) == length, "a segment of another length")
                found = reader.check_segment(data, pin)
                require(struct.unpack_from("<Q", data, 8) == (count,), "another number of objects")
                objects.update(found)
        rows = tables.execute("SELECT branch, tip, commits FROM knotrail_head").fetchall()
    heads = {branch: tip for branch, tip, _ in rows}
    graphs, commits = {}, {}
    for _, tip, count in rows:
        history = reader.history(objects, tip)
        require(len(history) == count, "another number of commits")
        for pin, commit in history.items():
            if pin not in commits:
                graphs[pin], _ = reader.check_commit(objects, commit, graphs)
                commits[pin] = commit, graphs[pin]
    return heads, commits


def spell_out(heads, commits):
    lines = [f"head {branch} {heads[branch].hex()}" for branch in sorted(heads)]
    for pin in sorted(commits):
        commit, graph = commits[pin]
        lines.append(" ".join(["commit", pin.hex(), *(parent.hex() for parent in commit.parents)]))
        lines += reader.format_graph(graph)
    return "\n".join(lines) + "\n"


def judge(database):
    try:
        return spell_out(*read_repository(database))
    except (Refused, OSError, sqlite3.DatabaseError):
        return REFUSED


def main():
    require(len(sys.argv) == 2, "one directory is needed")
    counts, differ = Counter(), []
    for expected in sorted(Path(sys.argv[1]).glob("*/expected")):
        said = expected.read_text()
        found = judge(expected.with_name(DATABASE))
        if found != said:
            differ.append(expected.parent.name)
        counts["repositories"] += 1
        counts["refused by both"] += found == said == REFUSED
        counts["states read by both"] += found.count("\ncommit ") if found == said else 0
    print(*(f"{count:6} {what}" for what, count in counts.items()), sep="\n")
    print("\n".join(f"differs: {name}" for name in differ) or "all as expected")
    # An empty directory shows nothing.
    return 1 if differ or not counts["refused by both"] or not counts["states read by both"] else 0


if __name__ == "__main__":
    sys.exit(main())