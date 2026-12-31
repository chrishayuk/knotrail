"""Independent scoring. Only the examples and unlabelled pool enter search."""

from pathlib import Path
from itertools import product
import json
import sys
import tempfile

sys.path.insert(0, str(Path("../invent").resolve()))
from chain import call, search, verify  # noqa: E402

pool = list(product(range(7), repeat=2))
lessons = [[2, 2, 4], [3, 2, 6], [4, 3, 12], [5, 4, 20]]


def transitions(path):
    config = dict(
        pool=pool,
        lessons=lessons,
        cycles=True,
        unit=True,
        fuel=96,
        size=3,
        commit=False,
    )

    def fit(**changes):
        return call(path, "fit", exe="transition", **(config | changes))

    controls = {
        "acyclic": fit(cycles=False),
        "two": fit(size=2),
        "no_unit": fit(unit=False),
    }
    assert all(r["stats"]["fitted"] == 0 for r in controls.values())
    a = fit(commit=True)
    assert a["signatures"] == 1 and a["stats"]["total"] == 8
    pin = a["pin"]

    def read(inputs, **kw):
        return call(path, "read", exe="transition", pin=pin, inputs=inputs, **kw)

    pts = list(product(range(7, 23), repeat=2))
    ans = read(pts)
    assert ans["program"] == a["program"]
    assert all(z == x * y for (z, _), (x, y) in zip(ans["answers"], pts, strict=True))
    trace = read([[3, 2], [0, 9], [31, 2], [32, 2], [-1, 2], [2, -1]])
    assert [z for z, _ in trace["answers"]] == [6, 0, 62, None, None, -2]
    edge = [2, 0]
    broken = read(pts, cut=edge)
    assert all(z is None for z, _ in broken["answers"])
    assert read([[0, 9]], cut=edge)["answers"] == [[0, 1]]
    assert read([[3, 2]], limit=9)["answers"] == [[None, 9]]
    assert read(pts) == ans and read(pool)["answers"] == [
        [x * y, 3 * x + 1] for x, y in pool
    ]
    call(path, "read", exe="transition", inputs=pts, pin="0" * 64, ok=False)
    return dict(
        controls=controls,
        fit=a,
        cold=trace,
        fresh=len(pts),
        blocked=len(pts),
        visits=sum(v for _, v in ans["answers"]),
        restored=True,
    )


def flag_test(path):
    cfg = dict(
        pool=pool,
        lessons=list(lessons),
        unit=False,
        flags=True,
        size=3,
        fuel=96,
        cycles=True,
        commit=False,
    )
    control = call(path, "fit", exe="transition", **(cfg | dict(cycles=False)))
    assert not control["stats"]["fitted"]
    steps = []
    while True:
        step = call(path, "fit", exe="transition", **cfg)
        steps.append(step)
        if step["signatures"] == 1:
            break
        x, y = step["next"]
        assert len(steps) < 5
        cfg["lessons"].append([x, y, x * y])
    saved = call(path, "fit", exe="transition", **(cfg | dict(commit=True)))
    assert all(a["src"] != 5 for a in saved["program"])
    assert [step["next"] for step in steps[:-1]] == [[0, 1], [1, 0]]
    pts = list(product(range(7, 23), repeat=2))
    r = call(path, "read", exe="transition", inputs=pts, pin=saved["pin"])
    assert saved["program"] == r["program"]
    correct = sum(z == x * y for (z, _), (x, y) in zip(r["answers"], pts, strict=True))
    assert correct == len(pts)

    return dict(
        control=control,
        steps=steps,
        lessons=cfg["lessons"],
        pin=saved["pin"],
        correct=correct,
    )


def alternative(path):
    ref = json.loads(Path("../invent/results/chain.json").read_text())
    d = ref["chain"]["library"]["definitions"][0]
    req = dict(
        pool=pool,
        lessons=d["lessons"],
        loops=True,
        guard=True,
        small=False,
        depth=3,
        commit=True,
    )
    start = call(path, "search", **req)
    assert start["search"]["definition"] == d["body"]

    def target(x, y):
        return x**3 + x * y

    pairs = [(2, 2), (3, 2), (4, 3), (5, 4)]
    req["lessons"] = [[x, y, target(x, y)] for x, y in pairs]
    off = search(path, req, pin=start["pin"], commit=False)
    assert off["matches"] == 0
    enabled = call(path, "promote", id=1, pin=start["pin"], enabled=True)
    result = call(path, "search", pin=enabled["pin"], **req)
    body = d["body"]
    expected = f"apply(x,add(y,apply(x,x,{body})),{body})"
    assert (
        result["search"]["definition"]
        == expected
        == ref["controls"]["alternative"]["definition"]
    )
    assert result["search"]["dependencies"] == [1, 1]
    pts = list(product(range(7, 17), repeat=2))
    checked = verify(path, result["pin"], 2, pts, target)
    assert checked["failed"] == 0
    withdrawn = call(path, "promote", pin=result["pin"], id=1, enabled=False)
    assert verify(path, withdrawn["pin"], 2, pts, target) == checked
    assert search(path, req, pin=withdrawn["pin"], commit=False) == off
    again = call(path, "promote", pin=withdrawn["pin"], id=1, enabled=True)
    assert again["content"] == result["content"] and again["pin"] != result["pin"]
    assert search(path, req, pin=again["pin"], commit=False) == result["search"]
    return dict(
        shape=expected,
        without=off["tried"],
        with_product=result["search"]["tried"],
        verified=checked,
        content=result["content"],
        restored=again["pin"],
    )


def power(path, prior):
    other = path.with_name("unrelated")
    unrelated = call(
        other,
        "fit",
        exe="transition",
        lessons=[[a, b, a + b] for a, b in pool],
        pool=pool,
        unit=True,
        cycles=True,
        size=2,
        fuel=96,
        commit=True,
    )
    kwargs = dict(
        pool=pool,
        lessons=[[2, 2, 4], [3, 2, 9], [2, 3, 8], [3, 3, 27]],
        unit=True,
        cycles=True,
        both_seeds=True,
        size=3,
        commit=False,
        fuel=96,
        parent=prior,
    )

    def fit(db=path, ok=True, **kw):
        return call(db, "fit", exe="transition", ok=ok, **(kwargs | kw))

    negatives = dict(
        denied=fit(parent=None),
        no_seed=fit(both_seeds=False),
        acyclic=fit(cycles=False),
        unrelated=fit(other, parent=unrelated["pin"]),
    )
    assert all(s["stats"]["fitted"] == 0 for s in negatives.values())
    parent = call(path, "read", exe="transition", pin=prior, inputs=pool)
    r = fit(commit=True)
    assert r["stats"]["candidates"] == negatives["unrelated"]["stats"]["candidates"]
    assert r["seed"] == 1 and r["program"][2]["op"] == 4
    pts = list(product(range(2, 8), range(7, 11)))

    def read(**kw):
        return call(path, "read", exe="transition", pin=r["pin"], inputs=pts, **kw)

    fresh = read()
    assert all(
        v == x**y and count == 3 * y + 1 + y * (3 * x + 1)
        for (x, y), (v, count) in zip(pts, fresh["answers"], strict=True)
    )
    assert all(z is None for z, _ in read(cut=[2, 0])["answers"])
    assert fresh == read()
    assert call(path, "read", exe="transition", pin=prior, inputs=pool) == parent
    assert fit(parent=None) == negatives["denied"]
    assert fit(ok=False, commit=True)["error"] == "stale parent"
    return dict(
        controls=negatives,
        unrelated=unrelated,
        fit=r,
        fresh=len(pts),
        blocked=len(pts),
        visits=sum(n for _, n in fresh["answers"]),
        first_trace=fresh["first_trace"],
        restored=True,
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(tmp)
        machine = transitions(root / "machine")
        print(
            json.dumps(
                dict(
                    machine=machine,
                    power=power(root / "machine", machine["fit"]["pin"]),
                    flags=flag_test(root / "flags"),
                    alternative=alternative(root / "alternative"),
                ),
                indent=2,
            )
        )
