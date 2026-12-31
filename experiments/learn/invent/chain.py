"""Only this independent evaluator has access to requested arithmetic targets."""

from itertools import product
import os
import sys
from pathlib import Path
import json
import tempfile
import subprocess

EXE = Path(os.environ["BIN"]) / "invent"


def call(db, op, ok=True, exe="invent", **kw):
    r = json.loads(
        subprocess.check_output(
            [EXE.parent / exe, db],
            input=json.dumps(dict(op=op, **kw)) + "\n",
            text=True,
        )
    )
    assert r["ok"] == ok, r
    return r


def search(db, req, **kw):
    return call(db, "search", **{**req, **kw})["search"]


def train(db, config, target):
    steps = []
    while True:
        r = search(db, config)
        steps.append(r)
        if r["next"] is None:
            break
        x, y = r["next"]
        config["lessons"].append([x, y, target(x, y)])
        assert len(steps) < 64
    assert r["signatures"] == 1, r
    commit = call(db, "search", **dict(config, commit=True))
    assert commit["search"] == r
    return commit, steps


def verify(db, pin, i, points, target):
    ans = call(db, "predict", pin=pin, id=i, inputs=points)["answers"]
    errors = [
        (x, y, z, target(x, y))
        for (x, y), (z, _) in zip(points, ans, strict=True)
        if z != target(x, y)
    ]
    return dict(
        n=len(points),
        failed=len(errors),
        first=errors[:4],
        visits=sum(t for _, t in ans),
    )


def chain(db):
    grid = list(product(range(7), repeat=2))
    targets = [lambda x, y: x * y, lambda x, y: x**y, lambda x, y: x**3 + y**3]
    teachers = [
        [(2, 2), (3, 2), (4, 3), (5, 4)],
        [(2, 2), (3, 2), (2, 3), (3, 3)],
        [(2, 2), (3, 2), (4, 3), (5, 4)],
    ]
    fresh = [
        list(product(range(7, 23), range(7, 23))),
        list(product(range(2, 8), range(7, 11))),
        list(product(range(7, 17), range(7, 17))),
    ]
    stages = []
    pin = None
    for i, f in enumerate(targets):
        req = dict(
            pin=pin,
            lessons=[[x, y, f(x, y)] for x, y in teachers[i]],
            pool=grid,
            depth=3,
            loops=True,
            guard=True,
            small=False,
            commit=False,
        )
        disabled = search(db, req)
        if i:
            before = call(db, "read", pin=pin)
            promoted = call(db, "promote", pin=pin, id=i, enabled=True)
            assert before == call(db, "read", pin=pin)
            req["pin"] = promoted["pin"]
        raw = search(db, req, loops=False)
        # Promote the language to bounded iteration only after the smaller
        # grammar has been exhausted on the current lessons.
        req["loops"] = raw["signatures"] == 0
        result, steps = train(db, req, f)
        pin = result["pin"]
        qualifications = [
            verify(db, pin, k + 1, fresh[k], targets[k]) for k in range(i + 1)
        ]
        assert all(r["failed"] == 0 for r in qualifications)
        stages.append(
            dict(
                without=disabled,
                straight=raw,
                steps=steps,
                qualifications=qualifications,
                pin=pin,
                content=result["content"],
            )
        )
    return dict(stages=stages, library=call(db, "read", pin=pin))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(tmp) / "learn"
        print(json.dumps(chain(path), indent=2))
