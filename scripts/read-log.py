#!/usr/bin/env python3
"""A second reader of a saved session (format 4), independent of check-log.py.

It was written from docs/session-format.md alone, by somebody who had read
neither check-log.py nor the Rust code, to show that the page is enough. Keep
it that way: change it from the page, not from the other reader. The part about
checkpoints came later, also from the page. Its author had seen parts of
check-log.py, but no Rust code. The page was then corrected from the Rust code
where it was wrong or left something open, and this followed the page.

Standard library only. Usage: read-log.py FILE.db [-v]
Exit status 0 if every session checks, 1 otherwise.
What the page lets no reader check without the graphs and the operations is
printed as NOT CHECKED, so that nobody takes it for checked.
"""
import hashlib, sqlite3, struct, sys

MAXU = 2**64 - 1
KINDS = {1: "Begin", 2: "Observe", 3: "Observe late", 4: "Replace", 5: "Withdraw",
         6: "Reinstate", 7: "Revise", 8: "Rebase", 9: "Contract",
         10: "Checkpoint", 11: "Verified", 12: "Cut"}
FINDINGS = {0: "the same", 1: "another commit", 2: "another result"}
WAITS = {0: "observation", 1: "use", 2: "declaration", 3: "topic"}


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
    if k == 12: raise Bad("kind %d (%s) is reserved" % (k, KINDS[k]))
    if k == 1:
        e["lineage"] = r.pin(); whose = r.u8()
        if whose > 1: raise Bad("the log of neither a session nor an evolution, but of %d" % whose)
        e["evolution"] = whose == 1; e["name"] = r.text(); e["contract"] = contract(r)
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
    elif k == 10:
        e["checkpoint"] = r.pin(); e["ticks"] = r.u64()
    elif k == 11:
        e["of"] = r.u64(); e["checkpoint"] = r.pin(); e["start"] = r.u64()
        e["finding"] = r.u8()
        if e["finding"] not in FINDINGS: raise Bad("finding %d is not known" % e["finding"])
        if e["finding"] == 1: e["at"] = (r.u64(), r.pin(), r.pin())
        elif e["finding"] == 2: e["at"] = (r.u64(), r.u64())
        e["methods"] = r.opt(r.pin); e["who"] = r.text()
    r.end()
    return e


def ascending(keys): return all(a < b for a, b in zip(keys, keys[1:]))


def wait(r):
    k = r.u8()
    if k not in WAITS: raise Bad("a wait of the unknown kind %d" % k)
    return (k, r.u64() if k == 1 else r.pin() if k == 3 else None)


def checkpoint(raw):
    """The content of a row of a checkpoint, with what it promises by itself."""
    r = Rd(raw)
    c = {"on": (r.u64(), r.pin()), "before": r.opt(r.pin), "causes": r.u64(), "contract": contract(r),
         "methods": r.opt(r.pin), "ticks": r.u64(), "results": {}}
    c["runs"] = [(r.u64(), r.pin()) for _ in range(r.u64())]
    places = []
    for _ in range(r.u64()):
        place = (r.u64(), r.u64()); cause = r.pin(); provenance = r.opt(r.pin)
        if provenance == cause: raise Bad("result %s: writes out a provenance that is its cause" % (place,))
        has = r.u8()
        if has > 1: raise Bad("result %s: is neither a value nor waiting, but %d" % (place, has))
        said = (r.pin(), r.blob()) if has else tuple(wait(r) for _ in range(r.u64()))
        if not said: raise Bad("result %s: waits for nothing" % (place,))
        places.append(place); c["results"][place] = (cause, provenance, has, said)
    r.end()
    if c["causes"] != 2: raise Bad("version of the rules for causes is %d" % c["causes"])
    if not c["runs"] or not ascending([t for t, _ in c["runs"]]): raise Bad("runs are missing or not ascending")
    if c["runs"][-1][0] > c["ticks"]: raise Bad("a run begins after the tick to come")
    if any(a == b for (_, a), (_, b) in zip(c["runs"], c["runs"][1:])): raise Bad("two runs in a row name one commit")
    if not c["ticks"]: raise Bad("it is of no tick")
    if not ascending(places): raise Bad("results are not ascending")
    if any(t >= c["ticks"] for t, _ in places): raise Bad("a result of a tick to come")
    return c


def commit_at(c, tick):
    """The commit that the runs name for a tick, None before the first run."""
    return next((pin for t, pin in reversed(c["runs"]) if t <= tick), None)


def say(e):
    k = e["kind"]; s = "%d %s commit %s" % (e["number"], KINDS[k], e["commit"].hex()[:12])
    if e["limit"]: s += " limit " + ",".join("-" if x == MAXU else str(x) for x in e["limit"])
    if k == 1: s += (" evolution" if e["evolution"] else " session") + " name %r lineage %s ops %s codec %s numerics %s" % (
        e["name"], e["lineage"].hex()[:8], e["contract"]["operations"].hex()[:8],
        e["contract"]["codec"].hex()[:8], e["contract"]["numerics"].hex()[:8] if e["contract"]["numerics"] else "-")
    elif k == 2: s += " tick %d: %s" % (e["tick"], " ".join("%d=%s" % (o, v.hex()) for o, v in e["values"]))
    elif k in (3, 4): s += " tick %d place %d := %s" % (e["tick"], e["occ"], e["value"].hex() if e["value"] is not None else "(restored)")
    elif k in (5, 6): s += " tick %d place %d" % (e["tick"], e["occ"])
    elif k == 7: s += " from tick %d reason %s" % (e["first"], e["reason"].hex()[:12] if e["reason"] else "-")
    elif k == 8: s += " starts from %s" % e["from"].hex()[:12]
    elif k == 9: s += " new contract"
    elif k == 10: s += " %s of %d ticks" % (e["checkpoint"].hex()[:12], e["ticks"])
    elif k == 11: s += " entry %d made again from %d by %r: %s%s" % (e["of"], e["start"], e["who"], FINDINGS[e["finding"]],
        " at tick %d" % e["at"][0] if e["finding"] else "")
    return s


class Log:
    """What the entries say, followed in order without graphs or operations."""

    def __init__(self, name, P, N):
        self.name = name; self.P = P; self.N = N
        self.evolution = None; self.commit = None; self.contract = None
        self.ticks = 0; self.observed = []; self.corrections = []; self.entries = {}
        # For each tick its commit, None where only the operations give it. Then
        # the entry that last touched what led to its commit, and to its results.
        self.commits = []; self.led = []; self.touched = []
        self.checkpoints = {}

    def touch(self, i, tick):
        """A tick is not what it was, and neither is what later ones build on it."""
        for t in range(max(tick, 0), self.ticks): self.touched[t] = i
        if self.evolution:
            for t in range(tick + 1, self.ticks): self.commits[t] = None; self.led[t] = i
        for c in self.checkpoints.values():
            if tick < c["ticks"]: c["void"] = True

    def follow(self, i, e, chain):
        k = e["kind"]; P = self.P; self.entries[i] = e
        if k == 1:
            if i: return
            self.evolution = e["evolution"]; self.commit = e["commit"]
            if e["name"] != self.name: P.append("Begin names %r, the row %r" % (e["name"], self.name))
        if "contract" in e: self.contract = e["contract"]["raw"]
        if k == 7 and self.evolution: P.append("entry %d revises, which no evolution does" % i)
        if k == 8 and not self.evolution: P.append("entry %d rebases, which no session does" % i)
        if k != 7 and not self.evolution and e["commit"] != self.commit:
            P.append("entry %d names another commit than the one before, but a session does not learn" % i)
        if k == 2:
            if e["tick"] != self.ticks: P.append("entry %d observes tick %d, expected %d" % (i, e["tick"], self.ticks))
            if not ascending([o for o, _ in e["values"]]): P.append("entry %d: occurrences not strictly ascending" % i)
            self.commits.append(self.commit); self.led.append(i); self.touched.append(i)
            self.observed.append(i); self.corrections.append({}); self.ticks += 1
        elif k in (3, 4, 5, 6):
            t = e["tick"]
            if t >= self.ticks: P.append("entry %d names tick %d that is not observed" % (i, t))
            else:
                self.touch(i, t)
                c = self.corrections[t].setdefault(e["occ"], {"r": None, "w": None})
                if k == 4: c["r"] = i if e["value"] is not None else None
                elif k == 5: c["w"] = i
                elif k == 6: c["w"] = None
        elif k == 7:
            if e["first"] > self.ticks: P.append("entry %d revises from tick %d, beyond %d" % (i, e["first"], self.ticks))
            self.touch(i, e["first"])
            for t in range(e["first"], self.ticks): self.commits[t] = e["commit"]; self.led[t] = i
        elif k == 8:
            self.touch(i, -1)
            if self.ticks: self.commits[0] = e["from"]; self.led[0] = i
        elif k == 10: self.name_checkpoint(i, e, chain)
        elif k == 11: self.verified(i, e)
        self.commit = e["commit"]

    def name_checkpoint(self, i, e, chain):
        if e["ticks"] != self.ticks:
            self.P.append("entry %d: a checkpoint of %d ticks, the log has %d" % (i, e["ticks"], self.ticks))
        if e["commit"] != self.commit: self.P.append("entry %d: a checkpoint does not change the commit" % i)
        standing = [n for n, c in self.checkpoints.items() if not c["void"]]
        # Everything as it is now, since later entries change it.
        self.checkpoints[i] = {
            "digest": e["checkpoint"], "ticks": e["ticks"], "commit": e["commit"], "contract": self.contract,
            "on": (i - 1, chain[i - 1]),
            # Those that count now. The row says which of them it builds on, or none.
            "counted": [n for n in standing if self.counts(n)], "builds": None,
            "commits": list(self.commits), "led": list(self.led), "touched": list(self.touched),
            "replaced": {(t, o): self.entries[at["r"]]["value"] for t, c in enumerate(self.corrections)
                         for o, at in c.items() if at["r"] is not None},
            # From which entry it was found equal, None if that does not count.
            "void": False, "equal": None, "different": [], "receipts": [], "row": None}

    def verified(self, i, e):
        c = self.checkpoints.get(e["of"]); start = e["start"]
        if c is None: self.P.append("entry %d verifies entry %d, which is no checkpoint before it" % (i, e["of"])); return
        if c["digest"] != e["checkpoint"]: self.P.append("entry %d verifies another checkpoint than entry %d names" % (i, e["of"]))
        if c["void"]: self.P.append("entry %d verifies the checkpoint of entry %d, which is void" % (i, e["of"]))
        if start != 0 and (start not in self.checkpoints or start >= e["of"]):
            self.P.append("entry %d: made again from entry %d, which is neither the first nor an earlier checkpoint" % (i, start)); return
        if e["commit"] != self.commit: self.P.append("entry %d: a receipt does not change the commit" % i)
        if start and not self.counts(start):
            self.P.append("entry %d: made again from checkpoint %d, which does not count there" % (i, start)); return
        c["receipts"].append((i, e))
        if e["finding"] == 0:
            if c["equal"] is None or start < c["equal"]: c["equal"] = start
            return
        if e["at"][0] > c["ticks"] - (e["finding"] == 2):
            self.P.append("entry %d: a difference at tick %d, which was not compared" % (i, e["at"][0]))
        if e["finding"] == 1 and e["at"][1] == e["at"][2]: self.P.append("entry %d: a difference between equal commits" % i)
        c["different"].append(e); self.doubt(e["of"])

    def doubt(self, number):
        """What was found equal from this checkpoint on does not count any more."""
        for n, c in self.checkpoints.items():
            if c["equal"] == number: c["equal"] = None; self.doubt(n)

    def counts(self, number):
        c = self.checkpoints[number]
        return not c["void"] and not c["different"] and c["equal"] is not None

    def usable(self, number):
        """Whether a session may go on from it: it and each one it builds on counts and is there."""
        while number is not None:
            c = self.checkpoints[number]
            if not self.counts(number) or not c["row"] or c["builds"] is False: return False
            number = c["builds"]
        return True


def check_checkpoints(db, sid, log, P, N, verbose):
    """Compares each checkpoint with the log and with the others. Returns the
    commits of ticks that they name, by the tick and the entry that led to it."""
    known = {}; results = {}; causes = {}; total = 0
    for number, raw in db.execute("select number, content from knotrail_checkpoint where session=? order by number", (sid,)):
        c = log.checkpoints.get(number)
        if c is None: P.append("checkpoint %d: no entry names it" % number); continue
        if sha(b"knotrail.checkpoint.4", bytes(raw)) != c["digest"]: P.append("checkpoint %d: digest is not that of its entry" % number)
        try: c["row"] = checkpoint(raw)
        except Bad as x: P.append("checkpoint %d: %s" % (number, x))
    for number, c in log.checkpoints.items():
        def bad(what): P.append("checkpoint %d: %s" % (number, what))
        row = c["row"]
        state = [w for w, is_so in (("void", c["void"]), ("found different", c["different"]), ("found equal", c["equal"] is not None)) if is_so]
        N.append("checkpoint %d of %d ticks: %s" % (number, c["ticks"], ", ".join(state) or "not verified"))
        if row is None: N.append("NOT CHECKED: the content of checkpoint %d, which has no whole row" % number); continue
        # It builds on any earlier checkpoint that counted when it was made, or on none.
        before = None
        if row["before"] is not None:
            named = [n for n, o in log.checkpoints.items() if n < number and o["digest"] == row["before"]]
            c["builds"] = named[0] if named else False
            if not named: bad("builds on a checkpoint that no earlier entry names")
            elif named[0] not in c["counted"]: bad("builds on checkpoint %d, which did not count when this one was made" % named[0])
            else: before = log.checkpoints[named[0]]
        if before and before["row"] and before["row"]["methods"] != row["methods"]:
            bad("builds on checkpoint %d, which names other methods" % named[0])
        for i, e in c["receipts"]:
            if e["methods"] != row["methods"]: bad("names other methods than its receipt, entry %d" % i)
            start = log.checkpoints[e["start"]]["row"] if e["start"] else None
            if start and start["methods"] != e["methods"]:
                bad("its receipt, entry %d, started from checkpoint %d, which names other methods" % (i, e["start"]))
        if row["on"] != c["on"]: bad("stands on another entry than the one before it")
        if row["contract"]["raw"] != c["contract"]: bad("is of another contract")
        if row["ticks"] != c["ticks"]: bad("is of %d ticks, its entry of %d" % (row["ticks"], c["ticks"]))
        if (row["before"] is None or before) and row["runs"][0][0] != (before["ticks"] if before else 0):
            bad("its runs begin at tick %d" % row["runs"][0][0])
        if commit_at(row, c["ticks"]) != c["commit"]: bad("names another commit for the tick to come than its entry")
        for e in c["different"]:
            # A receipt speaks for the commits that are in this checkpoint, not for those it builds on.
            if e["finding"] == 1 and commit_at(row, e["at"][0]) not in (None, e["at"][1]):
                bad("does not have the commit that the receipt says it has")
        total += len(row["results"])
        if verbose:
            for t, pin in row["runs"]: print("    checkpoint %d from tick %d commit %s" % (number, t, pin.hex()[:12]))
            for (t, o), (cause, _, has, said) in row["results"].items():
                print("    checkpoint %d tick %d place %d cause %s %s" % (number, t, o, cause.hex()[:12], said[1].hex() if has
                      else "waits for " + ", ".join(WAITS[k] + (" %d" % x if k == 1 else "") for k, x in said)))
        if c["different"]:
            N.append("NOT CHECKED: checkpoint %d against the log and the others, because it was found different" % number); continue
        for t in range(row["runs"][0][0], min(c["ticks"], len(c["commits"]))):
            pin = commit_at(row, t); key = (t, c["led"][t])
            if c["commits"][t] not in (None, pin): bad("tick %d ran on another commit by the log" % t)
            if known.setdefault(key, (pin, number))[0] != pin:
                bad("tick %d ran on another commit by checkpoint %d" % (t, known[key][1]))
        for (t, o), result in row["results"].items():
            cause, provenance, has, said = result
            if (t, o) in c["replaced"] and (not has or said[1] != c["replaced"][t, o] or provenance is not None):
                bad("tick %d place %d is not the replacement in the log" % (t, o))
            if t < len(c["touched"]):
                # Under other methods a result has another cause and can be another one.
                key = (t, o, c["touched"][t], c["contract"], row["methods"])
                if results.setdefault(key, (result, number))[0] != result:
                    bad("tick %d place %d is not what checkpoint %d says" % (t, o, results[key][1]))
            if causes.setdefault((cause, c["contract"]), ((has, said), number, t, o))[0] != (has, said):
                bad("tick %d place %d has the cause of another result, tick %d place %d of checkpoint %d"
                    % ((t, o) + causes[cause, c["contract"]][2:] + (causes[cause, c["contract"]][1],)))
    if total: N.append("NOT CHECKED: whether the operations give the %d results of checkpoints, and whether any is left out or too many" % total)
    if log.checkpoints:
        on = [n for n in log.checkpoints if log.usable(n)]
        N.append("goes on from %s" % ("checkpoint %d" % on[-1] if on else "the beginning"))
    return known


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
        causes = r.u64(); rc = contract(r); methods = r.opt(r.pin); nent = r.u64(); last = r.pin(); nticks = r.u64()
        delay = r.u64(); branch = r.opt(r.text); commit = r.pin(); refuted = r.u64(); index = r.opt(r.pin); sums = [r.u64() for _ in range(4)]; r.end()
    except Bad as x:
        return P + ["session row: %s" % x], N
    if causes != 2: P.append("version of the rules for causes is %d" % causes)
    if nent < 1: P.append("no entries")
    rows = db.execute("select number, entry, digest from knotrail_log where session=? order by number", (sid,)).fetchall()
    prev = bytes(32); first_digest = None; ents = []; chain = []
    contracts = []
    for i, (num, raw, dg) in enumerate(rows):
        raw = bytes(raw)
        if num != i: P.append("row %d of the log has number %d (gap or order)" % (i, num))
        want = sha(b"knotrail.log.4", prev, raw)
        if want != bytes(dg): P.append("entry at row %d: digest of the chain is not reproduced" % i)
        prev = want  # the chain goes on from what the bytes give
        chain.append(want)
        if i == 0: first_digest = want
        try: e = entry(raw)
        except Bad as x:
            P.append("entry at row %d: %s" % (i, x)); ents.append(None); continue
        if e["number"] != i: P.append("entry at row %d says number %d" % (i, e["number"]))
        if (e["kind"] == 1) != (i == 0): P.append("entry %d: Begin must be first and only first" % i)
        if "contract" in e: contracts.append((i, e["contract"]))
        ents.append(e)
        if verbose: print("    " + say(e))
    log = Log(name, P, N)
    for i, e in enumerate(ents):
        if e is not None: log.follow(i, e, chain)
    nobs = log.ticks; corr = log.corrections
    good = [e for e in ents if e is not None]
    if len(rows) != nent: P.append("row says %d entries, the log has %d" % (nent, len(rows)))
    if prev != last and rows: P.append("row's digest of the last entry is not that of the log")
    if nticks != nobs: P.append("row says %d ticks, the log observes %d" % (nticks, nobs))
    if good and good[-1]["commit"] != commit: P.append("row's commit is not that of the last entry")
    found = sum(e["kind"] == 11 and e["finding"] != 0 for e in good)
    if refuted != found: P.append("row says %d refuted checkpoints, the log has %d" % (refuted, found))
    if contracts and contracts[-1][1]["raw"] != rc["raw"]: P.append("row's contract is not the one the log names last")
    # ticks
    trs = db.execute("select tick, content, digest from knotrail_tick where session=? order by tick", (sid,)).fetchall()
    if [t for t, _, _ in trs] != list(range(nobs)): P.append("rows of ticks are %s, expected 0..%d" % ([t for t, _, _ in trs], nobs - 1))
    known = check_checkpoints(db, sid, log, P, N, verbose)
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
        if oe != log.observed[t]: P.append("tick %d: says Observe entry %d, the log %d" % (t, oe, log.observed[t]))
        exp = []
        for o in sorted(corr[t]):
            if corr[t][o]["r"] is not None: exp.append((o, 0, corr[t][o]["r"]))
            if corr[t][o]["w"] is not None: exp.append((o, 1, corr[t][o]["w"]))
        if got != exp: P.append("tick %d: corrections %s, the log gives %s" % (t, got, exp))
        if log.commits[t] is not None:
            if tc != log.commits[t]: P.append("tick %d: its commit is not the one the log gives" % t)
        elif (t, log.led[t]) in known:
            said, where = known[t, log.led[t]]
            if tc != said: P.append("tick %d: its commit is not the one of the checkpoint of entry %d" % (t, where))
        else: unchecked += 1
        if verbose: print("    tick %d commit %s observe-entry %d corrections %s" % (t, tc.hex()[:12], oe, got))
    if unchecked:
        N.append("NOT CHECKED: the commits of %d of %d ticks, which follow from the operations after a change to the past"
                 % (unchecked, len(trs)))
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
    for (o,) in db.execute("select distinct session from knotrail_checkpoint"):
        if o not in ids: print("checkpoints of session %r have no session row" % (o,)); bad = 1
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
