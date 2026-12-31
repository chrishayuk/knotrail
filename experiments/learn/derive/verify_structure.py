"""Protocol-only controls. Run each request in an independent process."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

EXE = Path(sys.argv[1]).resolve()
BASE = [["demo", [2, c, 7], y] for c, y in zip("abcd", [9, 14, -5, 5], strict=True)]
X = [["x", [2, "a", 3, "b", 4], 14], ["x", [2, "b", 3, "a", 4], 10]]
Y = [["y", [2, "a", 3, "b", 4], 20], ["y", [2, "b", 3, "a", 4], 14]]
D = [["x", [12, "c", 4, "c", 3], 5], ["y", [12, "c", 4, "c", 3], 11]]
E = [3, "a", 5, "b", 2]
Q = [
    ["x", E],
    ["y", E],
    ["?", E],
    ["z", [3, "a", 4]],
    ["x", [9, "c", 2, "c", 3]],
    ["y", [9, "c", 2, "c", 3]],
]


def ask(db, op, ok=True, **data):
    row = json.loads(
        subprocess.check_output(
            [EXE, db], input=json.dumps(dict(op=op, **data)) + "\n", text=True
        )
    )
    assert row["ok"] == ok, (data, row.get("error"))
    return row


def predict(db, fit, expected, queries=Q):
    pin = fit["pin"]
    assert ask(db, "read", pin=pin) == fit
    rows = ask(db, "predict", pin=pin, queries=queries)["rows"]
    assert [r["value"] for r in rows] == expected, [
        (r["value"], r["status"]) for r in rows
    ]
    for row in rows:
        if row["status"] != "ok":
            continue
        calls = {c["id"]: c for c in row["execution"]["calls"]}
        assert calls[row["root"]]["result"] == row["result"]
        for call in calls.values():
            for use in call["inputs"]:
                assert use["result"] == calls[use["source"]]["result"]
                assert use["provenance"] == calls[use["source"]]["provenance"]
    return rows


def study(root):
    db = root / "test"
    fit = ask(db, "fit", observations=BASE)
    assert len(fit["catalog"]) == 150
    tie = predict(
        db,
        fit,
        [None, None, 7],
        [["x", E], ["x", [2, "a", 2, "a", 2]], ["x", [3, "a", 4]]],
    )
    assert tie[1]["status"] == "ambiguous"
    one = ask(db, "append", pin=fit["pin"], observations=X)
    assert not one["split"]
    predict(db, one, [13, 13, 13, 7, None, None])
    two = ask(db, "append", pin=one["pin"], observations=Y + D)
    assert two["split"] and not two["scopes"][0]["survivors"]
    rows = predict(db, two, [13, 16, None, 7, 4, 10])
    assert (
        rows[0]["root"] == 2
        and rows[1]["root"] == 4
        and rows[2]["status"] == "unknown_context"
    )
    new = ask(root / "fresh", "fit", observations=BASE + X + Y + D)
    for k in ["state", "decisions", "scopes", "catalog", "split"]:
        assert two[k] == new[k], k
    assert two["pin"] != new["pin"]
    withheld = []
    for row, query in zip(rows[:2], Q[:2], strict=True):
        call = next(c for c in row["execution"]["calls"] if c["id"] == row["root"])
        use = next(i["use"] for i in call["inputs"] if i["source"] % 2 == 0)
        missing = ask(db, "withhold", pin=two["pin"], query=query, use=use)["rows"][0]
        assert (
            missing["value"] is None
            and missing["result"] is None
            and missing["status"] == "missing"
        )
        withheld.append(missing)
    assert rows == predict(db, two, [13, 16, None, 7, 4, 10])
    ask(db, "withhold", False, pin=two["pin"], query=Q[0], use=4)
    ask(db, "append", False, pin=one["pin"], observations=X)
    ask(db, "predict", False, pin=two["pin"], queries=[X[0]])
    conflict = ask(db, "append", pin=two["pin"], observations=[["x", *Y[0][1:]]])
    predict(db, conflict, [None, 16, None, 7, None, 10])
    restored = ask(db, "restore", pin=conflict["pin"], **{"from": two["pin"]})
    assert restored["state"] == two["state"] and restored["pin"] != two["pin"]
    predict(db, restored, [13, 16, None, 7, 4, 10])
    rewind = ask(db, "restore", pin=restored["pin"], **{"from": fit["pin"]})
    assert rewind["state"] == fit["state"]
    assert ask(db, "read", pin=two["pin"]) == two
    pooled = ask(
        root / "pooled", "fit", context_mode="pooled", observations=BASE + X + Y + D
    )
    predict(root / "pooled", pooled, [None, None, None, 7, None, None])
    separate = ask(
        root / "separate", "fit", context_mode="separate", observations=BASE + X
    )
    predict(root / "separate", separate, [13, None, None, 7, None, None])
    # Distinguish ties among equal-priority classes. Expose the association
    # using subtraction without teaching any 3- or 4-call examples.
    deep = [
        ["x", [7, "a", 2, "b", 4, "a", 3]],
        ["y", [7, "a", 2, "b", 4, "a", 3]],
        ["x", [7, "a", 2, "b", 4, "a", 3, "b", 5]],
        ["y", [7, "a", 2, "b", 4, "a", 3, "b", 5]],
    ]
    depth = predict(db, two, [18, 63, 30, 315], deep)
    return [one, two, rows, withheld, depth, conflict, restored]


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    (root / "one").mkdir()
    (root / "two").mkdir()
    a = study(root / "one")
    assert a == study(root / "two")
    print(json.dumps(a, sort_keys=True))
