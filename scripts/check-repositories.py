#!/usr/bin/env python3
"""Read whole repositories without the Rust code and compare every state.

Needs a directory that tests/storage_histories.rs filled:

    export KNOTRAIL_REPOSITORIES="$(mktemp -d)"
    cargo test --all-features --test storage_histories
    python3 scripts/check-repositories.py "$KNOTRAIL_REPOSITORIES"

Each repository there has a file that says what the Rust code read, or that it
refused. Some are damaged. This changes nothing but the logs of the databases.
"""

import contextlib
import sqlite3
import sys
from collections import Counter
from pathlib import Path

import ordered2_reader as reader
from ordered2_reader import Refused, require

DATABASE = "graph"
REFUSED = "refused\n"


def segments(database, tables):
    """Every segment of a repository as (bytes, pin)."""
    for pin, in tables.execute("SELECT pin FROM ordered2_pack"):
        pack = database.with_name(f"{database.name}.{pin.hex()}.pack")
        yield pack.read_bytes(), pin
    yield from tables.execute("SELECT data, pin FROM ordered2_segment")


def read_repository(database):
    """Return ({branch: tip}, {pin: (Commit, Graph)}) after a complete check."""
    with contextlib.closing(sqlite3.connect(database)) as tables:
        objects = {}
        for data, pin in segments(database, tables):
            objects.update(reader.check_segment(data, pin))
        heads = dict(tables.execute("SELECT branch, tip FROM ordered2_head"))
    graphs, commits = {}, {}
    for tip in heads.values():
        for pin, commit in reader.history(objects, tip).items():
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
