"""Prospective challenge to discovery from the same two end solutions."""

from pathlib import Path
import json
import sys
from itertools import product
from subprocess import check_output

binary, source, receipts = map(Path, sys.argv[1:])
info = json.loads(receipts.read_text())
grid = list(product(range(7), repeat=2))
tasks = {}
for m in [-1, 1]:
    for n in [-1, 0, 1]:
        for p in [-1, 0, 1]:
            tasks[f"{m}xy+{n}x+{p}y"] = [m * x * y + n * x + p * y for x, y in grid]
            tasks[f"{m}xxy+{n}xy+{p}y"] = [
                m * x * x * y + n * x * y + p * y for x, y in grid
            ]
tasks["power"] = [x**y for x, y in grid]
tasks["rev"] = [y**x for x, y in grid]


def probe(tag, ids, quota=415824, shuffle=None):
    graph = info[tag]["original"]
    q = dict(
        kind="offspring",
        pin=graph["pin"],
        root=graph["root"],
        enabled=ids,
        limit=quota,
        shuffle=shuffle,
        tasks=list(tasks.values()),
    )
    r = json.loads(
        check_output(
            [binary, source / tag],
            input=json.dumps(dict(op="hierarchy", query=q)).encode() + b"\n",
        )
    )
    assert r["ok"], r
    return r


p = info["single"]["cut"]
(neg,) = [
    row[4]
    for row in info["single"]["original"]["uses"]
    if row[3] == "callee" and row[4] != p
][:1]
r = dict(
    shared=probe("reuse", [p]),
    positive=probe("single", [p]),
    negative=probe("single", [neg]),
    split=probe("single", [p, neg]),
    equal=probe("single", [p, neg], 207912),
    fixed=probe("fixed", [p, neg]),
)
assert r["shared"]["fingerprint"] == r["positive"]["fingerprint"]
assert r["split"]["fingerprint"] == r["fixed"]["fingerprint"]
shuffled = [probe("single", [p, neg], 207912, seed) for seed in range(1, 9)]
print(json.dumps(dict(tasks=list(tasks), arms=r, shuffled=shuffled), indent=2))
