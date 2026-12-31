"""Acquisition observations for the promotion study, separate from the empty-library runs."""

from pathlib import Path
import os
import subprocess
import json
import itertools
import sys

exe = Path(os.environ["CARGO_TARGET_DIR"]) / "release" / "transition"


def rpc(path, **req):
    r = json.loads(
        subprocess.check_output([exe, path], input=json.dumps(req) + "\n", text=True)
    )
    assert r["ok"], r
    return r


def make(root):
    grid = list(itertools.product(range(7), repeat=2))
    programs = [
        lambda x, y: x * y,
        lambda x, y: x + y,
        lambda x, y: x - y,
        lambda x, y: y - x,
        lambda x, y: 2 * x + y,
        lambda x, y: 2 * (x + y),
        lambda x, y: x + x,
        lambda x, y: x + y,
    ]
    receipt = []
    for i, f in enumerate(programs):
        path = root / str(i)
        examples = [[x, y, f(x, y)] for x, y in grid]
        if i == 7:
            examples.reverse()
        args = dict(
            lessons=examples,
            pool=grid,
            unit=True,
            both_seeds=True,
            cycles=True,
            fuel=96,
            size=3,
        )
        r = rpc(path, op="fit", commit=True, **args)
        a = rpc(path, op="read", pin=r["pin"], inputs=grid)
        assert all(f(*pt) == z for pt, (z, _) in zip(grid, a["answers"], strict=True))
        receipt.append(r)
    assert (
        len({a["pin"] for a in receipt}) == len(receipt)
        and receipt[1]["program"] == receipt[-1]["program"]
    )
    return receipt


if __name__ == "__main__":
    print(json.dumps(make(Path(sys.argv[1])), indent=2))
