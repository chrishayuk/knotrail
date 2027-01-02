"""Project public confirmation receipts into fixed paired measurements. Never train on these rows."""

import json, gzip, subprocess, sys, hashlib, collections
from pathlib import Path


def store(name, raw, rows):
    data = dict(sha256=hashlib.sha256(raw).hexdigest(), rows=rows)
    Path("fixtures/" + name + ".json.gz").write_bytes(
        gzip.compress(
            json.dumps(data, separators=(",", ":"), sort_keys=True).encode(), mtime=0
        )
    )


raw = subprocess.check_output(
    ["git", "-C", sys.argv[1], "show", "1d1f669:search-study/xiii/results/c-2-out.gz"]
)
d = json.loads(gzip.decompress(raw))["roots"]
rows = []
for i, (p, t) in enumerate(zip(d["proof"], d["trace"], strict=True)):
    assert len(p) == 19 and [x[0] for x in p[1:]] == t[1]
    # off, full, half, expanded, selective (indices in Zero XIII names + 1).
    rows.append(
        [int(any(x != y for m, x, y, z in t[3:])), *[p[k] for k in (1, 2, 4, 8, 10)]]
    )
assert len(rows) == 16384
store("zero", raw, rows)
dir = Path(sys.argv[2])
raw = (dir / "outcomes.json").read_bytes()
report = json.loads((dir / "replication.json").read_text())["books"]
rows = []
for r in json.loads(raw):
    outcomes = r["outcomes"]
    j = r["selected"]
    role = (
        ["left3", "left2", "left1", "right1", "right2", "right3", "joint"][j]
        if j is not None
        else "frequency"
    )
    assert outcomes["context"] == outcomes[role]
    rows.append(
        [
            r["graph"],
            r["event"],
            int(r["available"]),
            j,
            *[
                outcomes[k]
                for k in (
                    "frequency",
                    "context",
                    "pooled",
                    "joint",
                    "sparse",
                    "dense",
                    "right1",
                    "right3",
                )
            ],
        ]
    )
assert len(set((x[0], x[1]) for x in rows)) == len(rows) == 1146
assert collections.Counter(x[0] for x in rows) == collections.Counter(
    {d["pin"]: d["counts"]["events"] for d in report.values()}
)
store(
    "qlm",
    raw,
    dict(
        rows=rows,
        author={
            k: [
                sum(d["methods"][k][m] for d in report.values())
                for m in ["exact", "changed", "repairs", "harms"]
            ]
            for k in ["context", "pooled", "joint", "sparse", "dense"]
        },
    ),
)
