"""Cold-process protocol and projection controls. No reference implementation."""

import itertools
import json
import subprocess
import sys
import tempfile
from pathlib import Path

EXE = Path(sys.argv[1]).resolve()
BASE = [[{}, [2, "a", 7], 9], [{}, [2, "b", 7], 14]]
E = [2, "a", 3, "b", 4]
F = [2, "b", 3, "a", 4]
Q = [3, "a", 5, "b", 2]


def attrs(a, b, c, d):
    return dict(zip("pqrs", map(str, (a, b, c, d)), strict=True))


def lesson(c, flag):
    return [[c, E, 14 if flag else 20], [c, F, 10 if flag else 14]]


def ask(db, op, ok=True, **data):
    result = json.loads(
        subprocess.check_output(
            [EXE, db], input=json.dumps(dict(op=op, **data)) + "\n", text=True
        )
    )
    assert result["ok"] == ok, (op, result.get("error"))
    return result


def score(db, model, queries, values):
    pin = model["pin"]
    assert ask(db, "read", pin=pin) == model
    rows = ask(db, "predict", pin=pin, queries=queries)["rows"]
    assert [r["value"] for r in rows] == values, [
        (r["status"], r["value"]) for r in rows[:8]
    ]
    for row in rows:
        if row["status"] != "ok":
            continue
        calls = {c["id"]: c for c in row["execution"]["calls"]}
        assert calls[row["root"]]["result"] == row["result"]
        for call in calls.values():
            for i in call["inputs"]:
                assert i["result"] == calls[i["source"]]["result"]
    return rows


def history(root):
    db = root / "auto"
    one = attrs(0, 0, 0, 0)
    two = attrs(1, 1, 0, 0)
    novel = attrs(1, 0, 8, 9)
    first = BASE + lesson(one, True)
    start = ask(db, "fit", observations=first)
    assert start["selected"] == [[]]
    tie = ask(db, "append", pin=start["pin"], observations=lesson(two, False))
    assert tie["selected"] == [["p"], ["q"]]
    checks = [[c, Q] for c in [one, two, novel, attrs(9, 1, 8, 9)]]
    rows = score(db, tie, checks, [13, 16, None, None])
    assert (
        rows[2]["status"] == "ambiguous" and rows[3]["status"] == "unknown_projection"
    )
    ext = ask(
        db, "append", pin=tie["pin"], observations=lesson(attrs(1, 0, 0, 0), False)
    )
    assert ext["selected"] == [["p"]]
    agreed = score(db, ext, checks, [13, 16, 16, None])
    missing = ask(db, "withhold", pin=ext["pin"], query=checks[0], use=5)["rows"][0]
    assert missing["value"] is None and agreed == score(
        db, ext, checks, [13, 16, 16, None]
    )
    full = ask(
        root / "full",
        "fit",
        observations=first + lesson(two, False) + lesson(attrs(1, 0, 0, 0), False),
    )
    assert (
        full["state"] == ext["state"]
        and full["pin"] != ext["pin"]
        and full["hypotheses"] == ext["hypotheses"]
    )
    ask(db, "append", False, pin=start["pin"], observations=lesson(one, False))
    ask(
        db,
        "append",
        False,
        pin=ext["pin"],
        observations=lesson({"bad": "field"}, False),
    )
    conflict = ask(db, "append", pin=ext["pin"], observations=lesson(two, True))
    assert not conflict["selected"]
    score(db, conflict, checks, [None] * 4)
    back = ask(db, "restore", pin=conflict["pin"], **{"from": tie["pin"]})
    assert back["state"] == tie["state"] and back["pin"] != tie["pin"]
    score(db, back, checks, [13, 16, None, None])
    assert ask(db, "read", pin=ext["pin"]) == ext
    # Full factorial training with irrelevant coordinates. Only p,q together
    # explain the label. Test unfamiliar combinations of the ignored features.
    data = list(BASE)
    for p, q, r, s in itertools.product(range(2), repeat=4):
        data += lesson(attrs(p, q, r, s), p != q)
    fit = ask(root / "pair", "fit", observations=data)
    assert fit["selected"] == [["p", "q"]] and len(fit["hypotheses"]) == 16
    assert all(
        sum(len(b["support"]) for b in h["buckets"]) == 32 for h in fit["hypotheses"]
    )
    score(root / "pair", fit, checks, [16, 16, 13, None])
    for name, opts in [
        ("fixed", dict(search="fixed", keys=["p"])),
        ("pool", dict(search="pooled")),
    ]:
        control = ask(root / name, "fit", observations=data, **opts)
        score(root / name, control, checks, [None] * 4)
    fixed = ask(
        root / "exact", "fit", observations=data, search="fixed", keys=["q", "p"]
    )
    score(root / "exact", fixed, checks, [16, 16, 13, None])
    nested = list(BASE)
    for p, q in itertools.product(range(2), repeat=2):
        nested += lesson(attrs(p, q, 0, 0), p == 0 or q == 1)
    local = ask(root / "local", "fit", observations=nested, search="local")
    local_rows = score(root / "local", local, [[one, Q], [novel, Q]], [13, 16])
    assert [r["selected"] for r in local_rows] == [[["p"]], [["p", "q"]]]
    return [start, tie, rows, ext, agreed, missing, conflict, back, fit, local_rows]


with tempfile.TemporaryDirectory() as tmp:
    p = Path(tmp)
    (p / "one").mkdir()
    (p / "two").mkdir()
    first = history(p / "one")
    assert first == history(p / "two")
    print(json.dumps(first, sort_keys=True))
