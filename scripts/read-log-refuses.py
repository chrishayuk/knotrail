#!/usr/bin/env python3
"""Shows that read-log.py can refuse: damages a copy of a saved session file in
one way at a time and expects exit status 1 for each, and 0 for the copy that
was left alone. Damage in checkpoints and receipts is written with every digest
made to fit, and has to be refused for the reason that is given beside it.

Standard library only. Usage: read-log-refuses.py FILE.db [-v]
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
    db.execute("insert into knotrail_log values(?,?,?,?)", (s, n, d, e))


def the_log_of_another_session(db, s):
    other = db.execute("select id from knotrail_session where id<>?", (s,)).fetchone()[0]
    db.execute("delete from knotrail_log where session=?", (s,))
    db.execute("insert into knotrail_log select ?, number, digest, entry from knotrail_log where session=?", (s, other))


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


def u64(n): return struct.pack("<Q", n)


def sha(*parts): return hashlib.sha256(b"".join(parts)).digest()


def sealed(db, s, change=lambda log, checkpoints: None, again=lambda log, checkpoints: None, refuted=None):
    """Changes entries and checkpoints and makes every digest fit, as a writer
    would. `again` comes after a checkpoint got its digests and before its own
    digest is taken. `refuted` is a wrong count for the row of the session. The bytes
    before the content of an entry are 42 without a limit."""
    log = [bytearray(e) for e, in db.execute("select entry from knotrail_log where session=? order by number", (s,))]
    rows = {n: bytearray(c) for n, c in db.execute("select number, content from knotrail_checkpoint where session=?", (s,))}
    change(log, rows)
    names, last, first = {}, bytes(32), None
    for n, e in enumerate(log):
        if e[8] == 10:
            old = bytes(e[42:74])
            if n in rows:
                c = rows[n]; c[8:40] = last
                if c[40]: c[41:73] = names.get(bytes(c[41:73]), c[41:73])
                again(n, c)
                names[old] = e[42:74] = sha(b"knotrail.checkpoint.4", c)
        elif e[8] == 11:
            e[50:82] = names.get(bytes(e[50:82]), e[50:82])
        last = sha(b"knotrail.log.4", last, e)
        first = first or last
        put(db, s, n, bytes(e), last)
    for n, c in rows.items():
        db.execute("update knotrail_checkpoint set content=? where session=? and number=?", (bytes(c), s, n))
    sums = [0] * 4
    for tick, content in db.execute("select tick, content from knotrail_tick where session=?", (s,)).fetchall():
        d = sha(b"knotrail.tick.4", first, u64(tick), content)
        db.execute("update knotrail_tick set digest=? where session=? and tick=?", (d, s, tick))
        sums = [(a + b) % 2**64 for a, b in zip(sums, struct.unpack("<4Q", d))]
    name, held = db.execute("select name, content from knotrail_session where id=?", (s,)).fetchone()
    at = after_methods(held, 8) + 8  # behind the causes, the contract, the methods and the count
    held = held[:at] + last + held[at + 32:-32] + struct.pack("<4Q", *sums)
    at += 32 + 16  # behind that digest, the ticks and the delay stands the optional branch
    at += 9 + struct.unpack("<Q", held[at + 1:at + 9])[0] if held[at] else 1
    at += 32  # and behind the commit the number of refuted checkpoints
    if refuted is None: refuted = sum(e[8] == 11 and e[90] != 0 for e in log)
    held = held[:at] + u64(refuted) + held[at + 8:]
    d = sha(b"knotrail.session.4", u64(len(name.encode())), name.encode(), held)
    db.execute("update knotrail_session set content=?, digest=? where id=?", (held, d, s))


def replaced(data, old, new):
    """Puts something in the place of the first bytes like these, also of another length."""
    at = data.index(old); data[at:at + len(old)] = new


def after_contract(data, at):
    """Where the contract that begins at `at` ends, and the optional name of the methods begins."""
    return at + 8 + struct.unpack("<Q", data[at:at + 8])[0]


def after_methods(data, at):
    at = after_contract(data, at)
    return at + 1 + 32 * data[at]


def contract_of(c):
    """Where the contract of a checkpoint begins."""
    return 41 + 32 * c[40] + 8


def runs_of(c):
    """Where the ticks of a checkpoint and then its runs stand."""
    return after_methods(c, contract_of(c))


def other_methods(data, at):
    """Puts another name of all methods in the place of the optional one at `at`."""
    data[at:at + 1 + 32 * data[at]] = b"\1" + b"\x5a" * 32


# The checkpoints of the fixture are entries 8, void, 12, which counts, and 15.
def only_sealed_again(db, s): sealed(db, s)


def a_receipt_that_found_a_difference(db, s):
    def change(log, rows): log[13][90:91] = b"\2" + u64(4) + u64(1)
    sealed(db, s, change)


def a_receipt_that_found_another_commit(db, s):
    def change(log, rows):
        at = runs_of(rows[12]) + 16 + 40
        log[13][90:91] = b"\1" + rows[12][at:at + 40] + bytes(32)
    sealed(db, s, change)


# The checkpoint of entry 15 builds on that of entry 12. Once a receipt at entry 13
# finds that one different, it did not count when the later one was made, which is
# refused. Without the row of the later one, nothing is left to refuse.
def a_difference_and_the_later_checkpoint_lost(db, s):
    a_receipt_that_found_a_difference(db, s)
    db.execute("delete from knotrail_checkpoint where session=? and number=15", (s,))


def another_commit_and_the_later_checkpoint_lost(db, s):
    a_receipt_that_found_another_commit(db, s)
    db.execute("delete from knotrail_checkpoint where session=? and number=15", (s,))


def a_receipt_with_its_finding_behind_its_name(db, s):
    def change(log, rows): log[13][90] = 2; log[13] += u64(4) + u64(1)
    sealed(db, s, change)


def a_receipt_that_names_a_commit_the_checkpoint_lacks(db, s):
    def change(log, rows): log[13][90:91] = b"\1" + u64(1) + bytes(32) + b"\1" * 32
    sealed(db, s, change)


def a_receipt_from_a_void_checkpoint(db, s):
    def change(log, rows): log[13][82:90] = u64(8)
    sealed(db, s, change)


def two_runs_on_one_commit(db, s):
    def change(log, rows): at = runs_of(rows[12]) + 16 + 40; rows[12][at + 8:at + 40] = rows[12][at - 32:at]
    sealed(db, s, change)


def a_result_that_waits_for_nothing(db, s):
    def change(log, rows): replaced(rows[15], b"\0" + u64(1) + b"\1" + u64(8), b"\0" + u64(0))
    sealed(db, s, change)


def a_checkpoint_lost(db, s):
    db.execute("delete from knotrail_checkpoint where session=? and number=12", (s,))


def a_byte_of_a_checkpoint(db, s):
    c, = db.execute("select content from knotrail_checkpoint where session=? and number=12", (s,)).fetchone()
    c = bytearray(c); c[-1] ^= 1
    db.execute("update knotrail_checkpoint set content=? where session=? and number=12", (bytes(c), s))


def a_checkpoint_under_another_session(db, s):
    db.execute("update knotrail_checkpoint set session=(select id from knotrail_session where id<>?) where number=12", (s,))


def a_checkpoint_under_no_session(db, s):
    db.execute("update knotrail_checkpoint set session=99 where number=12")


def the_log_of_an_evolution_called_one_of_a_session(db, s):
    def change(log, rows): log[0][74] = 0
    sealed(db, s, change)


def a_log_of_neither(db, s):
    def change(log, rows): log[0][74] = 2
    sealed(db, s, change)


def a_value_that_the_next_checkpoint_has_too(db, s):
    def change(log, rows): replaced(rows[12], struct.pack("<d", 0.75), struct.pack("<d", 0.5))
    sealed(db, s, change)


def a_cause_that_the_next_checkpoint_has_too(db, s):
    def change(log, rows): at = rows[12].index(struct.pack("<d", 0.75)) - 50; rows[12][at] ^= 1
    sealed(db, s, change)


def a_commit_of_a_tick_long_ago(db, s):
    def change(log, rows): rows[12][runs_of(rows[12]) + 16 + 40 + 8] ^= 1
    sealed(db, s, change)


def the_commit_for_the_tick_to_come(db, s):
    def change(log, rows): rows[15][runs_of(rows[15]) + 16 + 40 + 8] ^= 1
    sealed(db, s, change)


def runs_from_the_first_tick_behind_another_checkpoint(db, s):
    def change(log, rows): at = runs_of(rows[15]) + 16; rows[15][at:at + 8] = u64(0)
    sealed(db, s, change)


def a_checkpoint_of_a_tick_less(db, s):
    def change(log, rows): log[12][74:82] = u64(4)
    sealed(db, s, change)


def a_checkpoint_on_another_entry(db, s):
    def again(n, c):
        if n == 12: c[:8] = u64(10)
    sealed(db, s, again=again)


def a_checkpoint_on_another_log(db, s):
    def again(n, c):
        if n == 12: c[8] ^= 1
    sealed(db, s, again=again)


def a_checkpoint_that_follows_a_void_one(db, s):
    def change(log, rows): rows[12][40:41] = b"\1" + log[8][42:74]
    sealed(db, s, change)


def a_checkpoint_that_builds_on_none_and_lacks_the_first_ticks(db, s):
    def change(log, rows): rows[15][40:73] = b"\0"
    sealed(db, s, change)


def a_checkpoint_that_builds_on_one_that_no_entry_names(db, s):
    def change(log, rows): rows[15][41] ^= 1
    sealed(db, s, change)


def a_checkpoint_that_builds_on_a_later_one(db, s):
    def change(log, rows): rows[12][40:41] = b"\1" + log[15][42:74]
    sealed(db, s, change)


def a_checkpoint_of_another_contract(db, s):
    def change(log, rows): rows[12][after_contract(rows[12], contract_of(rows[12])) - 2] ^= 1
    sealed(db, s, change)


def a_receipt_for_a_void_checkpoint(db, s):
    def change(log, rows): log[13][42:82] = u64(8) + log[8][42:74]
    sealed(db, s, change)


def a_receipt_for_another_checkpoint(db, s):
    def change(log, rows): log[13][42:50] = u64(8)
    sealed(db, s, change)


def a_receipt_from_an_entry_that_is_no_checkpoint(db, s):
    def change(log, rows): log[13][82:90] = u64(7)
    sealed(db, s, change)


def a_receipt_with_an_unknown_finding(db, s):
    def change(log, rows): log[13][90] = 3
    sealed(db, s, change)


def a_receipt_that_changes_the_commit(db, s):
    def change(log, rows): log[13][9] ^= 1
    sealed(db, s, change)


def a_wait_of_an_unknown_kind(db, s):
    def change(log, rows): replaced(rows[15], b"\0" + u64(1) + b"\1" + u64(8), b"\0" + u64(1) + b"\4" + u64(8))
    sealed(db, s, change)


def a_checkpoint_on_one_of_other_methods(db, s):
    def change(log, rows): other_methods(rows[15], after_contract(rows[15], contract_of(rows[15])))
    sealed(db, s, change)


def a_receipt_of_other_methods(db, s):
    def change(log, rows): other_methods(log[13], 91)
    sealed(db, s, change)


def one_receipt_more(db, s, change=lambda log, rows: None):
    """Behind the last entry, a receipt for checkpoint 15 that started from checkpoint 12."""
    e, last = bytearray(row(db, s, 13)[0]), row(db, s, 15)[0]
    e[:8], e[9:42], e[42:50], e[50:82], e[82:90] = u64(16), last[9:42], u64(15), last[42:74], u64(12)
    db.execute("insert into knotrail_log values(?,?,?,?)", (s, 16, bytes(32), bytes(e)))
    held = bytearray(db.execute("select content from knotrail_session where id=?", (s,)).fetchone()[0])
    at = after_methods(held, 8); held[at:at + 8] = u64(17)
    db.execute("update knotrail_session set content=? where id=?", (bytes(held), s))
    sealed(db, s, change)


def a_receipt_that_started_from_a_checkpoint_of_other_methods(db, s):
    def change(log, rows):
        other_methods(rows[15], after_contract(rows[15], contract_of(rows[15])))
        other_methods(log[16], 91)
    one_receipt_more(db, s, change)


def a_wrong_number_of_refuted_checkpoints(db, s): sealed(db, s, refuted=1)


# What read-log.py has to accept, and what it has to say about it.
FINE = [(untouched, "goes on from checkpoint 12"), (only_sealed_again, "goes on from checkpoint 12"),
        (a_difference_and_the_later_checkpoint_lost, "goes on from the beginning"),
        (another_commit_and_the_later_checkpoint_lost, "goes on from the beginning"),
        (one_receipt_more, "goes on from checkpoint 15"),
        (a_checkpoint_lost, "NOT CHECKED: the content of checkpoint 12")]
CHECKPOINTS = [
    (a_byte_of_a_checkpoint, "digest is not that of its entry"),
    (a_checkpoint_under_another_session, "no entry names it"),
    (a_checkpoint_under_no_session, "have no session row"),
    (the_log_of_an_evolution_called_one_of_a_session, "a session does not learn"),
    (a_log_of_neither, "neither a session nor an evolution"),
    (a_value_that_the_next_checkpoint_has_too, "is not what checkpoint 12 says"),
    (a_cause_that_the_next_checkpoint_has_too, "is not what checkpoint 12 says"),
    (a_commit_of_a_tick_long_ago, "ran on another commit by checkpoint"),
    (the_commit_for_the_tick_to_come, "another commit for the tick to come"),
    (runs_from_the_first_tick_behind_another_checkpoint, "its runs begin at tick 0"),
    (a_checkpoint_of_a_tick_less, "a checkpoint of 4 ticks, the log has 5"),
    (a_checkpoint_on_another_entry, "stands on another entry"),
    (a_checkpoint_on_another_log, "stands on another entry"),
    (a_checkpoint_that_follows_a_void_one, "which did not count when this one was made"),
    (a_receipt_that_found_a_difference, "builds on checkpoint 12, which did not count"),
    (a_receipt_that_found_another_commit, "builds on checkpoint 12, which did not count"),
    (a_checkpoint_that_builds_on_none_and_lacks_the_first_ticks, "its runs begin at tick"),
    (a_checkpoint_that_builds_on_one_that_no_entry_names, "builds on a checkpoint that no earlier entry names"),
    (a_checkpoint_that_builds_on_a_later_one, "builds on a checkpoint that no earlier entry names"),
    (a_checkpoint_of_another_contract, "is of another contract"),
    (a_receipt_for_a_void_checkpoint, "which is void"),
    (a_receipt_for_another_checkpoint, "verifies another checkpoint"),
    (a_receipt_from_an_entry_that_is_no_checkpoint, "neither the first nor an earlier checkpoint"),
    (a_receipt_with_an_unknown_finding, "finding 3 is not known"),
    (a_receipt_with_its_finding_behind_its_name, "entry at row 13"),
    (a_receipt_that_names_a_commit_the_checkpoint_lacks, "does not have the commit that the receipt says"),
    (a_receipt_from_a_void_checkpoint, "which does not count there"),
    (two_runs_on_one_commit, "two runs in a row name one commit"),
    (a_result_that_waits_for_nothing, "waits for nothing"),
    (a_receipt_that_changes_the_commit, "a receipt does not change the commit"),
    (a_wait_of_an_unknown_kind, "unknown kind 4"),
    (a_checkpoint_on_one_of_other_methods, "builds on checkpoint 12, which names other methods"),
    (a_receipt_of_other_methods, "names other methods than its receipt, entry 13"),
    (a_receipt_that_started_from_a_checkpoint_of_other_methods, "started from checkpoint 12, which names other methods"),
    (a_wrong_number_of_refuted_checkpoints, "row says 1 refuted checkpoints, the log has 0"),
]
FAULTS = [a_byte_of_an_entry, a_byte_of_a_commit, a_byte_of_a_digest, a_byte_of_the_last_entry,
          two_entries_swapped, the_last_entry_dropped, a_middle_entry_dropped,
          a_middle_entry_dropped_and_the_rest_renumbered, one_entry_more_behind_the_end,
          the_log_of_another_session, a_row_of_a_tick_dropped,
          a_commit_of_a_tick_with_every_digest_made_to_fit]


def main():
    source, wrong = sys.argv[1], []
    with tempfile.TemporaryDirectory() as room:
        for fault, reason in FINE + [(fault, "") for fault in FAULTS] + CHECKPOINTS:
            copy = os.path.join(room, fault.__name__ + ".db")
            shutil.copyfile(source, copy)
            db = sqlite3.connect(copy)
            fault(db, longest(db))
            db.commit(); db.close()
            done = subprocess.run([sys.executable, READER, copy], stdout=subprocess.PIPE, text=True)
            said = [line for line in done.stdout.splitlines() if (fault, reason) in FINE or not line.startswith("  note")]
            what = fault.__name__.replace("_", " ")
            expected = 0 if (fault, reason) in FINE else 1
            if done.returncode != expected:
                wrong.append("%s: exit status %d, expected %d" % (what, done.returncode, expected))
            elif not any(reason in line for line in said):
                wrong.append("%s: not said: %s" % (what, reason))
            if "-v" in sys.argv: print("%s: exit status %d\n%s" % (what, done.returncode, "\n".join(
                line for line in said if "REFUSED" in line or (reason and reason in line))))
    for line in wrong:
        print(line)
    if not wrong:
        print("%d kinds of damage refused by read-log.py" % (len(FAULTS) + len(CHECKPOINTS)))
    sys.exit(1 if wrong else 0)


main()
