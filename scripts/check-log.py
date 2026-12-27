#!/usr/bin/env python3
"""Read saved sessions without the Rust code, from docs/session-format.md alone.

    python3 scripts/check-log.py              the pinned fixture, whole and damaged
    python3 scripts/check-log.py FILE         every session in a database

This prints what the tables say, one line for each session, entry and tick.
"""

import contextlib
import hashlib
import sqlite3
import sys
from pathlib import Path

DATA = Path(__file__).resolve().parents[1] / "tests/data"
FORMAT = 4
WORD = 1 << 64
BEGIN, OBSERVE, LATE, REPLACE, WITHDRAW, REINSTATE, REVISE, REBASE, CONTRACT = range(1, 10)
RESERVED = {10: "checkpoint", 11: "verified", 12: "cut"}
REPLACED, WITHDRAWN = 0, 1
TABLES = {
    "knotrail_session": ("id", "format", "digest", "content"),
    "knotrail_log": ("session", "number", "digest", "entry"),
    "knotrail_tick": ("session", "tick", "digest", "content"),
}


class Refused(Exception):
    """The file is not what the format allows."""


def require(condition, message):
    if not condition:
        raise Refused(message)


def digest(*parts):
    return hashlib.sha256(b"".join(parts)).digest()


def u64(number):
    return number.to_bytes(8, "little")


class Reader:
    """Takes content apart from the front."""

    def __init__(self, data):
        self.data = data

    def raw(self, length):
        require(length <= len(self.data), "content ends early")
        head, self.data = self.data[:length], self.data[length:]
        return head

    def number(self, size=8):
        return int.from_bytes(self.raw(size), "little")

    def pin(self):
        return self.raw(32)

    def blob(self):
        return self.raw(self.number())

    def text(self):
        try:
            return self.blob().decode()
        except UnicodeDecodeError as error:
            raise Refused("text is not UTF-8") from error

    def optional(self, read):
        flag = self.number(1)
        require(flag <= 1, "neither there nor absent")
        return read() if flag else None

    def contract(self):
        inner = Reader(self.blob())
        require(inner.blob() == b"knotrail.contract.1", "a contract of another format")
        contract = inner.pin(), inner.pin(), inner.optional(inner.pin)
        inner.finish()
        return contract

    def finish(self):
        require(not self.data, "something follows the content")


def shown(data):
    return "-" if data is None else data.hex()


def read_entry(kind, reader):
    """What an entry says as (value, text)."""
    if kind == BEGIN:
        said = reader.pin(), reader.text(), reader.contract()
        return said, " ".join([shown(said[0]), said[1], *map(shown, said[2])])
    if kind == OBSERVE:
        tick, values = reader.number(), []
        for _ in range(reader.number()):
            values.append((reader.number(), reader.blob()))
        nodes = [node for node, _ in values]
        require(nodes == sorted(set(nodes)), "occurrences are out of order")
        return (tick, None, None), str(tick) + "".join(
            f" {node}={shown(value)}" for node, value in values)
    if kind == LATE:
        tick, node, value = reader.number(), reader.number(), reader.blob()
        return (tick, node, value), f"{tick} {node}={shown(value)}"
    if kind == REPLACE:
        tick, node = reader.number(), reader.number()
        value = reader.optional(reader.blob)
        return (tick, node, value), f"{tick} {node}={shown(value)}"
    if kind in (WITHDRAW, REINSTATE):
        tick, node = reader.number(), reader.number()
        return (tick, node, None), f"{tick} {node}"
    if kind == REVISE:
        first, reason = reader.number(), reader.optional(reader.pin)
        return first, f"{first} {shown(reason)}"
    if kind == REBASE:
        base = reader.pin()
        return base, shown(base)
    if kind == CONTRACT:
        contract = reader.contract()
        return contract, " ".join(map(shown, contract))
    raise Refused(f"entry of the {RESERVED.get(kind, 'unknown')} kind {kind}")


class Session:
    """What a log says when it is followed without the consumer's operations."""

    def __init__(self):
        self.last = bytes(32)
        self.begin = self.contract = self.name = None
        self.entries = 0
        # By tick: entry, and the entry of each correction that counts.
        self.ticks = []
        self.commits = []
        self.commit = self.base = None
        self.is_evolution = False
        self.lines = []

    def follow(self, entry, expected):
        require(digest(b"knotrail.log.4", self.last, entry) == expected,
                f"entry {self.entries} is damaged")
        reader = Reader(entry)
        number, kind, commit = reader.number(), reader.number(1), reader.pin()
        limit = reader.optional(lambda: [reader.number() for _ in range(5)])
        require(limit != [WORD - 1] * 5, "a limit that bounds nothing")
        require(number == self.entries, "an entry is not in its place")
        require((kind == BEGIN) == (number == 0), "a log begins once")
        said, text = read_entry(kind, reader)
        reader.finish()
        if kind == BEGIN:
            _, self.name, self.contract = said
            self.begin, self.base = expected, commit
        elif kind == OBSERVE:
            require(said[0] == len(self.ticks), "a tick is missing")
            self.ticks.append((number, {}))
            self.commits.append(self.commit)
            # Only learning moves the next tick to another commit.
            self.is_evolution |= commit != self.commit
        elif kind in (REPLACE, WITHDRAW, REINSTATE):
            tick, node, value = said
            require(tick < len(self.ticks), "a correction of a tick to come")
            place = node, REPLACED if kind == REPLACE else WITHDRAWN
            if kind == WITHDRAW or value is not None:
                self.ticks[tick][1][place] = number
            else:
                self.ticks[tick][1].pop(place, None)
            self.is_evolution |= commit != self.commit
        elif kind == REVISE:
            require(said <= len(self.ticks), "a revision of a tick to come")
            self.commits[said:] = [commit] * (len(self.ticks) - said)
        elif kind == REBASE:
            self.base, self.is_evolution = said, True
        elif kind == CONTRACT:
            self.contract = said
        else:
            raise Refused("nothing can follow a late observation yet")
        self.commit, self.last = commit, expected
        self.entries += 1
        self.lines.append(f"{self.name} entry {number} {kind} {shown(commit)} "
                          f"{','.join(map(str, limit)) if limit else '-'} {shown(expected)} {text}")

    def tick(self, tick, content, expected):
        require(digest(b"knotrail.tick.4", self.begin, u64(tick), content) == expected,
                f"the row of tick {tick} is damaged")
        reader = Reader(content)
        commit, observed = reader.pin(), reader.number()
        corrections = [(reader.number(), reader.number(1), reader.number())
                       for _ in range(reader.number())]
        reader.finish()
        entry, counts = self.ticks[tick]
        wanted = [(*place, number) for place, number in sorted(counts.items())]
        require((observed, corrections) == (entry, wanted), f"tick {tick} is not what the log says")
        if not self.is_evolution:
            require(commit == self.commits[tick], f"tick {tick} ran on another commit")
        elif tick == 0:
            require(commit == self.base, "the first tick ran on another commit")
        self.lines.append(f"{self.name} tick {tick} {shown(commit)} {observed}" + "".join(
            f" {node}/{kind}={number}" for node, kind, number in corrections))


def check_session(tables, row):
    """The lines for one session, after a complete check."""
    key, name, version, content, expected = row
    require(version == FORMAT, f"format {version}")
    named = name.encode()
    require(digest(b"knotrail.session.4", u64(len(named)), named, content) == expected,
            "the row of the session is damaged")
    reader = Reader(content)
    is_evolution = reader.number(1)
    require(is_evolution <= 1, "neither a session nor an evolution")
    causes, contract = reader.number(), reader.contract()
    reader.optional(reader.pin)  # the name of all methods
    entries = reader.number()
    last, ticks, delay = reader.pin(), reader.number(), reader.number()
    branch, commit = reader.optional(reader.text), reader.pin()
    reader.optional(reader.pin)  # an index, which can be lost
    total = [reader.number() for _ in range(4)]
    reader.finish()

    session = Session()
    for number, entry, sealed in tables.execute(
            "SELECT number, entry, digest FROM knotrail_log WHERE session=? ORDER BY number", [key]):
        require(number == session.entries, "an entry is missing")
        session.follow(entry, sealed)
    require((session.entries, session.last) == (entries, last), "the end of the log is another one")
    require((session.name, session.contract) == (name, contract), "the log is of another session")
    require((len(session.ticks), session.commit) == (ticks, commit), "the log ends elsewhere")
    require(causes == 2, f"causes of version {causes}")
    require(is_evolution or not session.is_evolution, "only an evolution learns")
    session.is_evolution = bool(is_evolution)

    count, added = 0, [0] * 4
    for tick, content, sealed in tables.execute(
            "SELECT tick, content, digest FROM knotrail_tick WHERE session=? ORDER BY tick", [key]):
        require(tick == count and tick < ticks, "a tick is missing or too many")
        session.tick(tick, content, sealed)
        words = [int.from_bytes(sealed[at:at + 8], "little") for at in range(0, 32, 8)]
        added = [(a + b) % WORD for a, b in zip(added, words)]
        count += 1
    require((count, added) == (ticks, total), "the rows of the ticks are not the last ones")
    return [f"{name} entries {entries} ticks {ticks} delay {delay} branch {branch or '-'} "
            f"commit {shown(commit)}", *session.lines]


def check(tables):
    rows = tables.execute(
        "SELECT id, name, format, content, digest FROM knotrail_session ORDER BY id").fetchall()
    return "".join(line + "\n" for row in rows for line in check_session(tables, row))


def is_refused(tables):
    try:
        check(tables)
    except Refused:
        return True
    return False


def check_damage(tables):
    """Change every byte and leave out every row. Returns how often."""
    done = 0
    for table, columns in TABLES.items():
        # The one that can be long is the last, so that the others are read without it.
        found = [column[1] for column in tables.execute(f"PRAGMA table_info({table})")]
        require([name for name in found if name in columns] == list(columns)
                and found[-1] == columns[-1], f"other columns: {table} {found}")
    for table, (owner, number, *blobs) in TABLES.items():
        for row in tables.execute(f"SELECT {owner}, {number}, {', '.join(blobs)} FROM {table}").fetchall():
            place = f"WHERE {owner}={row[0]} AND {number}={row[1]}"
            for column, data in zip(blobs, row[2:]):
                for at in range(len(data)):
                    damaged = bytearray(data)
                    damaged[at] ^= 1 << at % 8
                    tables.execute(f"UPDATE {table} SET {column}=? {place}", [bytes(damaged)])
                    require(is_refused(tables), f"unnoticed: {table} {place} {column} {at}")
                    done += 1
                tables.execute(f"UPDATE {table} SET {column}=? {place}", [data])
            if table != "knotrail_session":
                tables.execute("SAVEPOINT lost")
                tables.execute(f"DELETE FROM {table} {place}")
                require(is_refused(tables), f"unnoticed: {table} {place} is gone")
                tables.execute("ROLLBACK TO lost")
                done += 1
    return done


def main():
    if len(sys.argv) > 1:
        with contextlib.closing(sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)) as tables:
            print(check(tables), end="")
        return
    with contextlib.closing(sqlite3.connect(":memory:")) as tables:
        with contextlib.closing(sqlite3.connect(DATA / "session-4.db")) as pinned:
            pinned.backup(tables)
        said = check(tables)
        require(said == (DATA / "session-4.txt").read_text(), "the fixture says something else")
        damaged = check_damage(tables)
        require(check(tables) == said, "the damage was not taken back")
    print(f"read {len(said.splitlines())} lines and refused {damaged} damaged files")


if __name__ == "__main__":
    main()
