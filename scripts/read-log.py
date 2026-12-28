#!/usr/bin/env python3
"""A second reader of a saved session (format 4), independent of check-log.py.

It was written from docs/session-format.md alone, by somebody who had read
neither check-log.py nor the Rust code, to show that the page is enough. Keep
it that way: change it from the page, not from the other reader.

Standard library only. Usage: read-log.py FILE.db [-v]
Exit status 0 if every session checks, 1 otherwise.
Commits of ticks that the page lets no reader check without the operations are
counted and printed as NOT CHECKED, so that nobody takes them for checked.
"""
import hashlib, sqlite3, struct, sys

MAXU = 2**64 - 1
KINDS = {1: "Begin", 2: "Observe", 3: "Observe late", 4: "Replace", 5: "Withdraw",
         6: "Reinstate", 7: "Revise", 8: "Rebase", 9: "Contract",
         10: "Checkpoint", 11: "Verified", 12: "Cut"}


class Bad(Exception):
    pass


class Rd:
    def __init__(self, b):
        self.b = bytes(b); self.i = 0
    def take(self, n):
        if self.i + n > len(self.b):
            raise Bad("content ends early (wanted %d bytes at %d of %d)" % (n, self.i, len(self.b)))
        v = self.b[self.i:self.i + n]; self.i += n; return v
    def u8(self): return self.take(1)[0]
    def u64(self): return struct.unpack("<Q", self.take(8))[0]
    def pin(self): return self.take(32)
    def blob(self): return self.take(self.u64())
    def text(self):
        try: return self.blob().decode("utf-8")
        except UnicodeDecodeError: raise Bad("text is not UTF-8")
    def opt(self, f):
        t = self.u8()
        if t == 0: return None
        if t == 1: return f()
        raise Bad("optional marker is %d" % t)
    def end(self):
        if self.i != len(self.b): raise Bad("%d bytes follow the content" % (len(self.b) - self.i))


def sha(*parts):
    h = hashlib.sha256()
    for p in parts: h.update(p)
    return h.digest()


def u64b(n): return struct.pack("<Q", n)


def contract(r):
    raw = r.blob()
    c = Rd(raw)
    tag = c.blob()
    if tag != b"knotrail.contract.1": raise Bad("contract of another format: %r" % tag)
    ops = c.pin(); codec = c.pin(); num = c.opt(c.pin); c.end()
    return {"raw": raw, "operations": ops, "codec": codec, "numerics": num}


def entry(raw):
    r = Rd(raw)
    e = {"number": r.u64(), "kind": r.u8(), "commit": r.pin()}
    def lim():
        v = [r.u64() for _ in range(5)]
        if all(x == MAXU for x in v): raise Bad("a limit that limits nothing is written out")
        return v
    e["limit"] = r.opt(lim)
    k = e["kind"]
    if k not in KINDS: raise Bad("kind %d is not known" % k)
    if k >= 10: raise Bad("kind %d (%s) is reserved" % (k, KINDS[k]))
    if k == 1:
        e["lineage"] = r.pin(); e["name"] = r.text(); e["contract"] = contract(r)
    elif k == 2:
        e["tick"] = r.u64(); n = r.u64(); e["values"] = [(r.u64(), r.blob()) for _ in range(n)]
    elif k == 3:
        e["tick"] = r.u64(); e["occ"] = r.u64(); e["value"] = r.blob()
    elif k == 4:
        e["tick"] = r.u64(); e["occ"] = r.u64(); e["value"] = r.opt(r.blob)
    elif k in (5, 6):
        e["tick"] = r.u64(); e["occ"] = r.u64()
    elif k == 7:
        e["first"] = r.u64(); e["reason"] = r.opt(r.pin)
    elif k == 8:
        e["from"] = r.pin()
    elif k == 9:
        e["contract"] = contract(r)
    r.end()
    return e


def say(e):
    k = e["kind"]; s = "%d %s commit %s" % (e["number"], KINDS[k], e["commit"].hex()[:12])
    if e["limit"]: s += " limit " + ",".join("-" if x == MAXU else str(x) for x in e["limit"])
    if k == 1: s += " name %r lineage %s ops %s codec %s numerics %s" % (
        e["name"], e["lineage"].hex()[:8], e["contract"]["operations"].hex()[:8],
        e["contract"]["codec"].hex()[:8], e["contract"]["numerics"].hex()[:8] if e["contract"]["numerics"] else "-")
    elif k == 2: s += " tick %d: %s" % (e["tick"], " ".join("%d=%s" % (o, v.hex()) for o, v in e["values"]))
    elif k in (3, 4): s += " tick %d place %d := %s" % (e["tick"], e["occ"], e["value"].hex() if e["value"] is not None else "(restored)")
    elif k in (5, 6): s += " tick %d place %d" % (e["tick"], e["occ"])
    elif k == 7: s += " from tick %d reason %s" % (e["first"], e["reason"].hex()[:12] if e["reason"] else "-")
    elif k == 8: s += " starts from %s" % e["from"].hex()[:12]
    elif k == 9: s += " new contract"
    return s


def check_session(db, sid, name, fmt, content, digest, verbose):
    """Returns (problems, notes)."""
    P = []; N = []
    if fmt != 4: return ["format is %r, not 4" % (fmt,)], N
    nb = name.encode() if isinstance(name, str) else bytes(name)
    # The name as a text, so with its length, then the content without one.
    if sha(b"knotrail.session.4", u64b(len(nb)), nb, content) != bytes(digest):
        P.append("digest of the session row is not reproduced")
    try:
        r = Rd(content)
        is_evo = r.u8(); causes = r.u64(); rc = contract(r); methods = r.opt(r.pin); nent = r.u64(); last = r.pin(); nticks = r.u64()
        delay = r.u64(); branch = r.opt(r.text); commit = r.pin(); index = r.opt(r.pin); sums = [r.u64() for _ in range(4)]; r.end()
    except Bad as x:
        return P + ["session row: %s" % x], N
    if is_evo > 1: P.append("neither a session nor an evolution: %d" % is_evo)
    if causes != 2: P.append("version of the rules for causes is %d" % causes)
    if nent < 1: P.append("no entries")
    rows = db.execute("select number, entry, digest from knotrail_log where session=? order by number", (sid,)).fetchall()
    prev = bytes(32); first_digest = None; ents = []
    contracts = []
    for i, (num, raw, dg) in enumerate(rows):
        raw = bytes(raw)
        if num != i: P.append("row %d of the log has number %d (gap or order)" % (i, num))
        want = sha(b"knotrail.log.4", prev, raw)
        if want != bytes(dg): P.append("entry at row %d: digest of the chain is not reproduced" % i)
        prev = want  # the chain goes on from what the bytes give
        if i == 0: first_digest = want
        try: e = entry(raw)
        except Bad as x:
            P.append("entry at row %d: %s" % (i, x)); ents.append(None); continue
        if e["number"] != i: P.append("entry at row %d says number %d" % (i, e["number"]))
        if (e["kind"] == 1) != (i == 0): P.append("entry %d: Begin must be first and only first" % i)
        if "contract" in e: contracts.append((i, e["contract"]))
        ents.append(e)
        if verbose: print("    " + say(e))
    # replay
    nobs = 0; cur = None; tick_commit = []; tick_entry = []; corr = []  # corr[t] = {occ: {"r":n|None,"w":n|None}}
    occs = []; rebase = None; begin_commit = None
    revises = False; learns = False; corrects = False
    for i, e in enumerate(ents):
        if e is None: continue
        k = e["kind"]
        if k == 1:
            begin_commit = e["commit"]
            if e["name"] != (name if isinstance(name, str) else None): P.append("Begin names %r, the row %r" % (e["name"], name))
        elif k == 2:
            if e["tick"] != nobs: P.append("entry %d observes tick %d, expected %d" % (i, e["tick"], nobs))
            o = [x for x, _ in e["values"]]
            if any(b <= a for a, b in zip(o, o[1:])): P.append("entry %d: occurrences not strictly ascending" % i)
            tick_commit.append(cur); tick_entry.append(i); corr.append({}); occs.append(set(o)); nobs += 1
        elif k in (3, 4, 5, 6):
            t = e["tick"]
            if t >= nobs: P.append("entry %d names tick %d that is not observed" % (i, t))
            else:
                c = corr[t].setdefault(e["occ"], {"r": None, "w": None})
                if k == 4: c["r"] = i if e["value"] is not None else None
                elif k == 5: c["w"] = i
                elif k == 6: c["w"] = None
        elif k == 7:
            if e["first"] > nobs: P.append("entry %d revises from tick %d, beyond %d" % (i, e["first"], nobs))
            for t in range(e["first"], nobs): tick_commit[t] = e["commit"]
        elif k == 8:
            rebase = e["from"]
        if k == 7: revises = True
        elif k == 8 or (i > 0 and e["commit"] != cur): learns = True
        if k in (3, 4, 5, 6): corrects = True
        if i == 0: begin_commit = e["commit"]
        cur = e["commit"]
    good = [e for e in ents if e is not None]
    if len(rows) != nent: P.append("row says %d entries, the log has %d" % (nent, len(rows)))
    if prev != last and rows: P.append("row's digest of the last entry is not that of the log")
    if nticks != nobs: P.append("row says %d ticks, the log observes %d" % (nticks, nobs))
    if good and good[-1]["commit"] != commit: P.append("row's commit is not that of the last entry")
    if contracts and contracts[-1][1]["raw"] != rc["raw"]: P.append("row's contract is not the one the log names last")
    # ticks
    trs = db.execute("select tick, content, digest from knotrail_tick where session=? order by tick", (sid,)).fetchall()
    if [t for t, _, _ in trs] != list(range(nobs)): P.append("rows of ticks are %s, expected 0..%d" % ([t for t, _, _ in trs], nobs - 1))
    # The row says which it is. Only a session revises and only an evolution learns.
    if revises and learns: P.append("the log revises as a session and learns as an evolution")
    evo = is_evo == 1
    if evo and revises: P.append("an evolution that revises")
    if not evo and learns: P.append("a session that learns")
    unknown = False
    tot = [0, 0, 0, 0]; unchecked = 0
    for t, c, dg in trs:
        c = bytes(c); dg = bytes(dg)
        if first_digest and sha(b"knotrail.tick.4", first_digest, u64b(t), c) != dg: P.append("tick %d: digest not reproduced" % t)
        for j in range(4): tot[j] = (tot[j] + struct.unpack("<Q", dg[8 * j:8 * j + 8])[0]) & MAXU
        try:
            r = Rd(c); tc = r.pin(); oe = r.u64(); n = r.u64(); got = [(r.u64(), r.u8(), r.u64()) for _ in range(n)]; r.end()
        except Bad as x:
            P.append("tick %d: %s" % (t, x)); continue
        if t >= nobs: continue
        if oe != tick_entry[t]: P.append("tick %d: says Observe entry %d, the log %d" % (t, oe, tick_entry[t]))
        exp = []
        for o in sorted(corr[t]):
            if corr[t][o]["r"] is not None: exp.append((o, 0, corr[t][o]["r"]))
            if corr[t][o]["w"] is not None: exp.append((o, 1, corr[t][o]["w"]))
        if got != exp: P.append("tick %d: corrections %s, the log gives %s" % (t, got, exp))
        if evo:
            start = rebase if rebase is not None else begin_commit
            if t == 0 and tc != start: P.append("tick 0: its commit is not the one the evolution started from")
            elif t > 0: unchecked += 1
        elif unknown: unchecked += 1
        elif tc != tick_commit[t]: P.append("tick %d: its commit is not the one the log gives" % t)
        if verbose: print("    tick %d commit %s observe-entry %d corrections %s" % (t, tc.hex()[:12], oe, got))
    if unchecked:
        N.append("NOT CHECKED: the commits of %d of %d ticks (%s)" % (unchecked, len(trs),
            "an evolution, whose commits follow from the operations" if evo
            else "neither a session nor an evolution by the log, and it corrects"))
    if tot != sums: P.append("sum of the digests of the rows of ticks differs")
    N.append("entries %d ticks %d delay %d branch %s commit %s" % (nent, nticks, delay, branch, commit.hex()[:12]))
    return P, N


def main():
    path = sys.argv[1]; verbose = "-v" in sys.argv
    db = sqlite3.connect("file:%s?mode=ro" % path, uri=True)
    bad = 0
    ss = db.execute("select id, name, format, content, digest from knotrail_session order by id").fetchall()
    ids = set(s[0] for s in ss)
    for (o,) in db.execute("select distinct session from knotrail_log"):
        if o not in ids: print("log rows of session %r have no session row" % (o,)); bad = 1
    for (o,) in db.execute("select distinct session from knotrail_tick"):
        if o not in ids: print("tick rows of session %r have no session row" % (o,)); bad = 1
    for sid, name, fmt, content, digest in ss:
        print("session %r (id %r)" % (name, sid))
        try:
            P, N = check_session(db, sid, name, fmt, bytes(content), digest, verbose)
        except Bad as x:
            P, N = [str(x)], []
        for n in N: print("  note: " + n)
        for p in P: print("  REFUSED: " + p)
        if P: bad = 1
        else: print("  ok")
    sys.exit(bad)


if __name__ == "__main__":
    main()
