"""Extract only paired changes from the public synthetic Lexical experiment."""

import sys
import math
import gzip
import json
import hashlib
import pathlib

p = pathlib.Path(sys.argv[1])


def slots(mask):
    return [i for i in range(64) if mask & (1 << i)]


def row(rec):
    a = rec["arms"]
    d = rec["delta"]
    chosen = slots(a["learn"]["mask"])
    other = slots(a["shared"]["mask"])
    diffs = [[], []]
    for i in chosen:
        group = i // 8
        v = math.fsum(d[group * 8 : group * 8 + 8]) / 8
        baseline = next((d[j] for j in other if j // 8 == group), v)
        diffs[0].append(d[i] - v)
        diffs[1].append(d[i] - baseline)
    return list(map(math.fsum, diffs))


data = {}
for r in map(json.loads, gzip.open(p)):
    data.setdefault(r["family"], []).append(
        [r["id"], row(r["immediate"]), row(r["terminal"])]
    )
for k, v in data.items():
    v.sort()
    assert [r[0] for r in v] == list(range(100, 132))
print(
    json.dumps(
        dict(worlds=data, source=hashlib.sha256(p.read_bytes()).hexdigest()),
        sort_keys=True,
        indent=2,
    )
)
