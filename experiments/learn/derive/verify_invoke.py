"""Producer-side protocol tests using only fresh-process stdin/stdout."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile

WORKER = Path(sys.argv[1]).resolve()
TRAIN = [
    [2, "u", 7, 5],
    [2, "v", 7, 14],
    [2, "w", 7, 9],
    [2, "t", 7, -5],
    [2, "?", 2, 4],
]
EXTEND = [[8, "?", 7, 56], [7, "u", 20, 13], [3, "p", 7, 10]]
QUERIES = [
    [4, "u", 9],
    [6, "v", 3],
    [7, "t", 13],
    [6, "w", 6],
    [4, "u", 9, "v", 3],
    [6, "w", 8, "u", 3],
    [4, "?", 9],
    [4, "z", 9],
]


def request(path, op, ok=True, **payload):
    line = json.dumps(dict(op=op, **payload)) + "\n"
    row = json.loads(subprocess.check_output([WORKER, path], input=line, text=True))
    assert row["ok"] == ok, (op, row.get("error"))
    return row


def evaluate(db, fit, answers):
    pin = fit["pin"]
    assert fit == request(db, "read", pin=pin)
    res = request(db, "predict", pin=pin, queries=QUERIES)
    assert [r["value"] for r in res["rows"]] == answers
    for row in res["rows"]:
        if row["status"] != "ok":
            continue
        calls = {c["id"]: c for c in row["execution"]["calls"]}
        assert len(calls) == len(row["bindings"]) * 2 + 1
        for b in row["bindings"]:
            call = calls[b["call"]]
            selected = next(d for d in fit["decisions"] if d["id"] == b["decision"])
            assert selected["cue"] == b["cue"] and selected["binding"] == b["binding"]
            assert b["sources"] == [i["source"] for i in call["inputs"]]
            for i in call["inputs"]:
                source = calls[i["source"]]
                for k in ("result", "value", "provenance"):
                    assert source[k] == i[k]
        assert row["result"] == calls[len(calls) - 1]["result"]
    return res


def history(root):
    db = root / "learn"
    fit = request(db, "fit", observations=TRAIN)
    assert [d["reason"] for d in fit["decisions"]] == ["accepted"] * 4 + ["ambiguous"]
    assert all(len(d["candidates"]) == 6 for d in fit["decisions"])
    good = [5, 18, -6, 12, 15, -11, None, None]
    before = evaluate(db, fit, good)
    assert before["rows"][4]["bindings"][1]["sources"] == [2, 5]
    assert before["rows"][5]["bindings"][1]["sources"] == [5, 2]
    assert (
        before["rows"][6]["status"] == "unresolved"
        and before["rows"][7]["status"] == "unknown"
    )
    new = request(db, "append", pin=fit["pin"], observations=EXTEND)
    assert new["parents"] == [fit["pin"]]
    after = evaluate(db, new, good[:6] + [36, None])
    assert before == evaluate(db, fit, good)
    full = request(root / "full", "fit", observations=TRAIN + EXTEND)
    assert new["state"] == full["state"] and new["decisions"] == full["decisions"]
    request(db, "append", False, pin=fit["pin"], observations=EXTEND)
    request(db, "predict", False, pin=new["pin"], queries=[[2, "u", 3, 1]])
    request(db, "predict", False, pin=new["pin"], queries=[[2, "u", 3]], op_hint="sub")
    request(db, "predict", False, pin=new["pin"], queries=[[2**62, "v", 4]])
    request(db, "read", False, pin="f" * 64)
    request(db, "append", False, pin=new["pin"], observations=[[2**62, "w", 4, 0]])
    conflict = request(db, "append", pin=new["pin"], observations=[[2, "u", 7, -5]])
    assert conflict["decisions"][0]["reason"] == "inconsistent"
    assert (
        request(db, "predict", pin=conflict["pin"], queries=[QUERIES[0]])["rows"][0][
            "status"
        ]
        == "unresolved"
    )
    assert evaluate(db, new, good[:6] + [36, None]) == after
    fixed = request(root / "fixed", "fit", observations=TRAIN, fixed_order=True)
    assert all(len(d["candidates"]) == 3 for d in fixed["decisions"])
    trial = evaluate(root / "fixed", fixed, [None, 18, -6, 12, None, None, None, None])
    opposite = request(root / "swapped", "fit", observations=[[2, "u", 7, -5]])
    assert (
        request(root / "swapped", "predict", pin=opposite["pin"], queries=[QUERIES[0]])[
            "rows"
        ][0]["value"]
        == -5
    )
    return [fit, before, new, after, conflict, fixed, trial, opposite]


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    (root / "a").mkdir()
    (root / "b").mkdir()
    first = history(root / "a")
    assert first == history(root / "b")
    print(json.dumps(first, sort_keys=True))
