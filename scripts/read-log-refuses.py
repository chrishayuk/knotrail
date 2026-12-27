#!/usr/bin/env python3
"""Shows that read-log.py can refuse: damages a copy of a saved session file in
one way at a time and expects exit status 1 for each, and 0 for the copy that
was left alone.

Standard library only. Usage: read-log-refuses.py FILE.db
"""
import hashlib, os, shutil, sqlite3, struct, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
READER = os.path.join(HERE, "read-log.py")


def longest(db):
    """The session with the most entries."""
    return db.execute("select session from knotrail_log group by session order by count(*) desc, session").fetchone()[0]


def row(db, s, n):
    return db.execute("select entry, digest from knotrail_log where session=? and number=?", (s, n)).fetchone()


def put(db, s, n, entry, digest):
    db.execute("update knotrail_log set entry=?, digest=? where session=? and number=?", (entry, digest, s, n))


def count(db, s):
    return db.execute("select count(*) from knotrail_log where session=?", (s,)).fetchone()[0]


def untouched(db, s):
    pass


def a_byte_of_an_entry(db, s):
    e, d = row(db, s, 2); e = bytearray(e); e[-3] ^= 1; put(db, s, 2, bytes(e), d)


def a_byte_of_a_commit(db, s):
    e, d = row(db, s, 4); e = bytearray(e); e[20] ^= 0x10; put(db, s, 4, bytes(e), d)


def a_byte_of_a_digest(db, s):
    e, d = row(db, s, 3); d = bytearray(d); d[5] ^= 4; put(db, s, 3, e, bytes(d))


def a_byte_of_the_last_entry(db, s):
    n = count(db, s) - 1; e, d = row(db, s, n); e = bytearray(e); e[-1] ^= 0x80; put(db, s, n, bytes(e), d)


def two_entries_swapped(db, s):
    a, b = row(db, s, 5), row(db, s, 6); put(db, s, 5, *b); put(db, s, 6, *a)


def the_last_entry_dropped(db, s):
    db.execute("delete from knotrail_log where session=? and number=?", (s, count(db, s) - 1))


def a_middle_entry_dropped(db, s):
    db.execute("delete from knotrail_log where session=? and number=5", (s,))


def a_middle_entry_dropped_and_the_rest_renumbered(db, s):
    a_middle_entry_dropped(db, s)
    later = db.execute("select number from knotrail_log where session=? and number>5 order by number", (s,)).fetchall()
    for (n,) in later:
        db.execute("update knotrail_log set number=? where session=? and number=?", (n - 1, s, n))


def one_entry_more_behind_the_end(db, s):
    n = count(db, s); e, d = row(db, s, n - 1)
    db.execute("insert into knotrail_log values(?,?,?,?)", (s, n, e, d))


def the_log_of_another_session(db, s):
    other = db.execute("select id from knotrail_session where id<>?", (s,)).fetchone()[0]
    db.execute("delete from knotrail_log where session=?", (s,))
    db.execute("insert into knotrail_log select ?, number, entry, digest from knotrail_log where session=?", (s, other))


def a_row_of_a_tick_dropped(db, s):
    db.execute("delete from knotrail_tick where session=? and tick=1", (s,))


def a_commit_of_a_tick_with_every_digest_made_to_fit(db, s):
    """What no digest shows: only the rule for the commit of a tick does. This
    writes as a writer would, so it follows the format page for three digests."""
    def words(d): return struct.unpack("<4Q", d)
    first = row(db, s, 0)[1]
    content, old = db.execute("select content, digest from knotrail_tick where session=? and tick=0", (s,)).fetchone()
    content = bytearray(content); content[3] ^= 0x20; content = bytes(content)
    new = hashlib.sha256(b"knotrail.tick.4" + bytes(first) + struct.pack("<Q", 0) + content).digest()
    db.execute("update knotrail_tick set content=?, digest=? where session=? and tick=0", (content, new, s))
    name, held = db.execute("select name, content from knotrail_session where id=?", (s,)).fetchone()
    sums = struct.unpack("<4Q", held[-32:])
    sums = [(a - b + c) % 2**64 for a, b, c in zip(sums, words(bytes(old)), words(new))]
    held = bytes(held[:-32]) + struct.pack("<4Q", *sums)
    name = name.encode()
    digest = hashlib.sha256(b"knotrail.session.4" + struct.pack("<Q", len(name)) + name + held).digest()
    db.execute("update knotrail_session set content=?, digest=? where id=?", (held, digest, s))


FAULTS = [a_byte_of_an_entry, a_byte_of_a_commit, a_byte_of_a_digest, a_byte_of_the_last_entry,
          two_entries_swapped, the_last_entry_dropped, a_middle_entry_dropped,
          a_middle_entry_dropped_and_the_rest_renumbered, one_entry_more_behind_the_end,
          the_log_of_another_session, a_row_of_a_tick_dropped,
          a_commit_of_a_tick_with_every_digest_made_to_fit]


def main():
    source, wrong = sys.argv[1], []
    with tempfile.TemporaryDirectory() as room:
        for fault in [untouched] + FAULTS:
            copy = os.path.join(room, fault.__name__ + ".db")
            shutil.copyfile(source, copy)
            db = sqlite3.connect(copy)
            fault(db, longest(db))
            db.commit(); db.close()
            status = subprocess.run([sys.executable, READER, copy], stdout=subprocess.DEVNULL).returncode
            expected = 0 if fault is untouched else 1
            if status != expected:
                wrong.append("%s: exit status %d, expected %d" % (fault.__name__.replace("_", " "), status, expected))
    for line in wrong:
        print(line)
    if not wrong:
        print("%d kinds of damage refused by read-log.py" % len(FAULTS))
    sys.exit(1 if wrong else 0)


main()
