"""End-to-end labelled tasks. Only this evaluator has naming and scoring laws."""

from library import rpc
from itertools import product
from pathlib import Path
import sys
import json

polypanel = [(2, 2), (3, 2), (2, 3), (3, 3), (0, 1), (1, 0), (5, 4), (4, 5)]
square = list(product(range(7, 23), repeat=2))


def evaluate(path, r, target, pts):
    def run(pin, points, **kw):
        return rpc(path, op="read", pin=pin, inputs=points, **kw)

    helper = run(r["helper"], square)
    full = run(r["pin"], pts)

    def score(observations, ins, f):
        return sum(
            z == f(x, y)
            for (z, _), (x, y) in zip(observations["answers"], ins, strict=True)
        )

    assert full == run(r["pin"], pts)
    assert helper == run(r["helper"], square)
    assert helper["program"] == r["selection"]["helper"]
    assert full["program"] == r["selection"]["caller"]
    calls = [i for i, s in enumerate(full["program"]) if s["op"] == 4]
    cuts = []
    for c in calls:
        blocked = run(r["pin"], pts, cut=[c, 0])
        cuts.append([c, sum(v is None for v, n in blocked["answers"])])
    assert full == run(r["pin"], pts)
    return dict(
        helper_product=score(helper, square, lambda x, y: x * y),
        helper_total=len(square),
        correct=score(full, pts, target),
        total=len(pts),
        visits=sum(n for _, n in full["answers"]),
        cut=cuts,
        trace=full["first_trace"],
        content=full["content"],
        restored=True,
    )


def trial(path, f, points, pts, last=False):
    lessons = [[x, y, f(x, y)] for x, y in points]
    steps = []
    for _ in range(10):
        r = rpc(
            path,
            op="study",
            query=dict(kind="joint", lessons=lessons, commit=True, last_equal=last),
        )
        steps.append(r)
        print(
            path.name,
            r["signatures"],
            len(r["eligible"]),
            r.get("next"),
            r.get("selection"),
            file=sys.stderr,
            flush=True,
        )
        if "next" not in r:
            break
        x, y = r["next"]
        lessons.append([x, y, f(x, y)])
    result = dict(lessons=lessons, steps=steps, last_equal=last)
    if "pin" in r:
        result["scored"] = evaluate(path, r, f, pts)
    return result


def run(root):
    for name, target, points, pts, last in [
        ("power", pow, polypanel[:4], list(product(range(2, 8), range(7, 11))), False),
        ("reverse", pow, polypanel[:4], list(product(range(2, 8), range(7, 11))), True),
        (
            "squareplus",
            lambda x, y: x * x + y,
            polypanel,
            list(product(range(7, 17), repeat=2)),
            False,
        ),
        (
            "squaretimes",
            lambda x, y: x * x * y,
            polypanel,
            list(product(range(7, 17), repeat=2)),
            False,
        ),
    ]:
        result = trial(root / name, target, points, pts, last)
        print(result.get("scored", {}).get("correct"), file=sys.stderr, flush=True)
        (root / (name + ".json")).write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    run(Path(sys.argv[1]))
