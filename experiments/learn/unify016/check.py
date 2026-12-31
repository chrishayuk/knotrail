"""Replay original conformance then inspect full predictions in independent processes."""

import runpy
from pathlib import Path

base = runpy.run_path(str(Path(__file__).resolve().parent.parent / "unify015/check.py"))
run, fit = base["run"], base["fit"]
p = fit("ambiguous", [[[2, 2], 4]], ids=[1, 2], calls=1, depth=1)
rows = [[2, 3], [2, 2], [2, 129], [2, 3]]


def query(**kwargs):
    return run("ambiguous", "audit", pin=p["pin"], rows=rows, **kwargs)


r = query()
assert r == query()
assert r["roots"] == p["roots"]
assert r["answers"] == [None, 4, None, None]
for g in r["groups"]:
    assert g["members"] == [
        k for k, y in zip(r["roots"], r["matrix"]) if y == g["signature"]
    ]
assert sum(len(g["members"]) for g in r["groups"]) == 8
assert len(r["groups"]) > 1 and len(r["groups"]) < 8
assert r["work"]["calls"] == r["cached"]["calls"] + r["cached"]["hits"]
assert r["cached"]["visits"] < r["work"]["visits"]
assert query(cut=1)["groups"] == [dict(signature=[None] * 4, members=p["roots"])]
assert query() == r
assert (
    run("ambiguous", "audit", False, pin=p["pin"], rows=rows, labels=[])["ok"] == False
)
zero = fit("nil", [[[2, 2], 0], [[2, 2], 1]], calls=1)
z = run("nil", "audit", pin=zero["pin"], rows=rows)
assert not z["groups"] and not z["matrix"] and not z["roots"]
large = fit("big", [[[1] * 7, 1]], ids=[1], depth=2, calls=2)
assert (
    run("big", "audit", False, pin=large["pin"], rows=[[1] * 7] * 512)["error"]
    == "audit_limit"
)
