"""Generate matched cold future receipts for the separate INVENT-001 interpreter."""

import itertools
import json
import sys
import shutil
from pathlib import Path
from subprocess import check_output

binary, out = map(Path, sys.argv[1:])
out.mkdir(exist_ok=False)
db = out / "library"
grid = list(itertools.product(range(7), repeat=2))


def rpc(path=db, worker="invent", **request):
    r = json.loads(
        check_output(
            [binary / worker, path], input=json.dumps(request).encode() + b"\n"
        )
    )
    assert r["ok"], r
    return r


def read(pin, id, pts, path=db):
    return rpc(path, op="predict", pin=pin, id=id, inputs=pts)["answers"]


def search(pin, fn, loops=False, path=db, commit=True):
    return rpc(
        path,
        op="search",
        pin=pin,
        lessons=[[x, y, fn(x, y)] for x, y in grid],
        pool=grid,
        depth=2,
        loops=loops,
        guard=loops,
        small=False,
        commit=commit,
    )


def qualification(pin, n, path=db):
    return sum(v for id in range(1, n + 1) for z, v in read(pin, id, grid, path))


# Each acquisition or promotion transaction cold-checks its parent and post-edit library.
ledger = []
q = 0
pin = None
n = 0
for op in [
    lambda x, y: x * y,
    1,
    lambda x, y: x**y,
    -1,
    2,
    lambda x, y: x**3 + y,
    -2,
    3,
    lambda x, y: x**3 + y + 1,
    1,
]:
    if callable(op):
        n += 1
        r = search(pin, op, n <= 2)
        work = r["search"]["visits"]
    else:
        r = rpc(op="promote", pin=pin, id=abs(op), enabled=op > 0)
        work = 0
    pin = r["pin"]
    new = qualification(pin, n)
    ledger.append(
        dict(
            pin=pin,
            candidates=r.get("search", {}).get("tried", 0),
            search=work,
            pre=q,
            post=new,
        )
    )
    q = new
base = pin
old = rpc(op="read", pin=base)
history = [
    dict(id=3, inputs=list(itertools.product(range(12, 19), range(7)))),
    dict(id=4, inputs=[[12, 2], [13, 7]]),
]
r = rpc(worker="consolidate", pin=pin, history=history, horizon=100000, commit=True)
assert r["adopted"] and r["parent"] == base
changed = r["pin"]
assert rpc(op="read", pin=base) == old


def cost(pin, work):
    total = 0
    vals = []
    for row in work:
        for z, v in read(pin, row["id"], row["inputs"]):
            assert z is not None
            total += v
            vals.append(z)
    return vals, total


blocks = {}
for name, h in [
    ("same", history),
    (
        "small",
        [dict(id=3, inputs=list(itertools.product(range(7), range(7)))), history[1]],
    ),
    ("sibling", [dict(id=1, inputs=history[0]["inputs"] + history[1]["inputs"])]),
    ("child", [dict(id=4, inputs=history[0]["inputs"] + history[1]["inputs"])]),
]:
    a, b = cost(base, h), cost(changed, h)
    assert a[0] == b[0] and len(a[0]) == 51
    blocks[name] = [a[1], b[1]]
assert blocks["same"] == [r["old_visits"], r["chosen_visits"]]
futures = []
for p in [base, changed]:
    path = out / ("old" if p == base else "revised")
    # Use the historical head on an independent fresh build for genuine append.
    if p == base:
        here = None
        size = 0
        for op in [
            lambda x, y: x * y,
            1,
            lambda x, y: x**y,
            -1,
            2,
            lambda x, y: x**3 + y,
            -2,
            3,
            lambda x, y: x**3 + y + 1,
            1,
        ]:
            if callable(op):
                size += 1
                here = search(here, op, size <= 2, path)["pin"]
            else:
                here = rpc(path, op="promote", pin=here, id=abs(op), enabled=op > 0)[
                    "pin"
                ]
        assert here == base
    else:
        shutil.copyfile(db, path)
    points = list(itertools.product(range(7, 17), range(10)))
    audit = []
    for id in range(1, 5):
        a = read(p, id, points, path)
        audit.append([sum(z is None for z, v in a), sum(v for z, v in a)])
        assert a == read(p, id, points, path)
    plan = search(p, lambda x, y: x**3 + y + 2, False, path)
    child = plan["pin"]
    ans = read(child, 5, points, path)
    assert ans == read(child, 5, points, path)
    assert all(z == x**3 + y + 2 for (x, y), (z, v) in zip(points, ans, strict=True))
    verdicts = []
    for k in range(-4, 7):
        v = search(child, lambda x, y: x**3 + y + k, False, path, False)["search"]
        verdicts.append([k, v["signatures"], v["matches"], v["visits"]])
    futures.append(
        dict(
            parent=p,
            pin=child,
            audit=audit,
            qualified=qualification(p, 4, path),
            checks=len(ans),
            work=sum(v for z, v in ans),
            acquire=plan["search"]["visits"],
            deps=plan["search"]["dependencies"],
            follow=verdicts,
        )
    )
for id in range(1, 5):
    assert [z for z, v in read(base, id, points)] == [
        z for z, v in read(changed, id, points)
    ]
assert [v[:2] for v in futures[0]["follow"]] == [v[:2] for v in futures[1]["follow"]]
print(
    json.dumps(
        dict(
            ledger=ledger,
            blocks=blocks,
            futures=futures,
            maintenance=r["cost"],
            plan=r["planning_visits"],
            common=sum(v["search"] + v["pre"] + v["post"] for v in ledger),
        ),
        indent=2,
    )
)
