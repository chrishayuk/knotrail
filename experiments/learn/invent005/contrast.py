"""Frozen caller contrast on independent native graphs and a budget boundary."""

import json
from pathlib import Path
from subprocess import check_output
import sys

binary, folder = sys.argv[1:]
folder = Path(folder)


def read(mode, task):
    d = json.loads((folder / (mode + ".measured")).read_text())
    chosen = next(r["selected"] for r in d["modes"][0]["steps"] if r["name"] == task)

    def probe(points, **kwargs):
        q = dict(
            op="hierarchy",
            query=dict(
                kind="read", pin=d["pin"], root=chosen["root"], inputs=points, **kwargs
            ),
        )
        r = json.loads(
            check_output([binary, folder / mode], input=json.dumps(q).encode() + b"\n")
        )
        assert r["ok"]
        return r

    return probe


cross = [[x, y] for x in range(2, 8) for y in range(7, 11)]


def trial(mode):
    probe = read(mode, "cross")
    normal = probe(cross)
    assert [v for v, w, c in normal["answers"]] == [x**y + x * x * y for x, y in cross]
    for dep in normal["dependencies"]:
        assert all(v is None for v, w, c in probe(cross, cut=dep)["answers"])
        assert probe(cross) == normal
    return normal


shared, split = map(trial, ["reuse", "single"])
assert len(shared["dependencies"]) == 1 and len(split["dependencies"]) == 2
assert [r[:2] for r in shared["answers"]] == [r[:2] for r in split["answers"]]
assert [r[2][0][3]["answer"] for r in shared["answers"]] == [x * x for x, y in cross]
assert [r[2][0][3]["answer"] for r in split["answers"]] == [-x * x for x, y in cross]
cases = [[2, 0], [31, 1], [32, 1], [32, 0], [1, 31], [1, 32]]
power = read("reuse", "power")
a = power(cases)
b = power(cases, cut=a["dependencies"][0])
assert [r[0] for r in a["answers"]] == [1, 31, None, 1, 1, None]
assert [r[0] for r in b["answers"]] == [1, None, None, 1, None, None]
assert power(cases) == a
print(
    json.dumps(
        {
            "split": split["answers"][0],
            "shared": shared["answers"][0],
            "power": [
                [p, a[0], a[1], len(a[2]), b[0]]
                for p, a, b in zip(cases, a["answers"], b["answers"], strict=True)
            ],
        },
        indent=2,
    )
)
