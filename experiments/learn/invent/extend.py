from chain import call, search, chain, verify
from pathlib import Path
from itertools import product
import tempfile
import random
import json


def campaign(db):
    primary = chain(db)
    states = primary["stages"]
    pins = [s["pin"] for s in states]
    defs = primary["library"]["definitions"]
    assert [s["steps"][-1]["dependencies"] for s in states] == [[], [1], [2, 2]]
    assert states[0]["straight"]["matches"] == 0
    for n in (1, 2):
        assert states[n]["without"]["matches"] == 0
    assert all(not q["failed"] for s in states for q in s["qualifications"])
    grid = list(product(range(7), repeat=2))
    base = dict(pool=grid, depth=3, loops=True, guard=True, small=False, commit=False)
    # Current graph still runs acquired computations while discovery is disabled.
    before = pins[-1]
    frozen = call(db, "read", pin=before)
    off = call(db, "promote", pin=before, id=1, enabled=False)
    no_base = call(db, "promote", pin=off["pin"], id=2, enabled=False)
    denied = search(db, base, pin=no_base["pin"], lessons=defs[2]["lessons"])
    assert denied["matches"] == 0
    restored1 = call(db, "promote", pin=no_base["pin"], id=1, enabled=True)
    restored = call(db, "promote", pin=restored1["pin"], id=2, enabled=True)
    assert restored["content"] == states[2]["content"] and restored["pin"] != before
    assert frozen == call(db, "read", pin=before)
    call(db, "promote", False, pin=before, id=1, enabled=False)
    # Independent off-grid suite including zero operands and strict loop limit.
    tests = []
    for i, f in enumerate(
        [lambda x, y: x * y, lambda x, y: x**y, lambda x, y: x**3 + y**3]
    ):
        cases = [
            (x, y) for x in range(0, 13) for y in range(0, 12) if (x, y) not in grid
        ]
        audit = verify(db, no_base["pin"], i + 1, cases, f)
        assert not audit["failed"]
        for pin in [before, restored["pin"], pins[i]]:
            assert (
                call(db, "predict", pin=pin, id=i + 1, inputs=cases)["answers"]
                == call(db, "predict", pin=no_base["pin"], id=i + 1, inputs=cases)[
                    "answers"
                ]
            )
        tests.append(audit)
    beyond = verify(db, before, 1, [(-2, 3), (129, 2), (2, -3)], lambda x, y: x * y)
    assert beyond["failed"] == 2
    alternate = [[x, y, x**3 + x * y] for x, y in [(2, 2), (3, 2), (4, 3), (5, 4)]]
    controls = dict(
        alternative=search(db, base, pin=pins[1], lessons=alternate),
        no_promotion=denied,
        fewer_constants=search(
            db, base, pin=pins[1], lessons=defs[1]["lessons"], small=True
        ),
    )
    assert controls["alternative"]["dependencies"] == [1, 1]
    # No direct route to cubic exponent in 0,1 at 3 operations.
    controls["small_poly"] = search(
        db, base, pin=before, lessons=defs[2]["lessons"], small=True
    )
    # Search the original four examples at each grammar restriction.
    scratch = db.parent / "scratch"
    lessons = defs[0]["lessons"][:4]
    controls["plain"] = search(scratch, base, lessons=lessons, guard=False, small=True)
    controls["single_update"] = search(
        scratch, base, lessons=lessons, depth=0, guard=False
    )
    controls["direct_only"] = search(
        scratch, base, lessons=lessons, loops=False, small=True
    )
    controls["no_repeat_power"] = search(
        db, base, pin=pins[1], lessons=defs[1]["lessons"], loops=False
    )
    call(scratch, "search", False, **dict(base, lessons=lessons, commit=True))
    # Equal cost random, fixed, direct indexed and unrestricted probe controls.
    remaining = [p for p in grid if list(p) not in [r[:2] for r in lessons]]
    # Compare to bounded planning and an optimal nonadaptive partition.
    from plan import decide
    from itertools import combinations

    rows = states[0]["steps"][0]["responses"]
    p = dict(rows=rows, budget=3, observations=[], costs=[1] * len(grid), depth="exact")
    plan = decide(p)
    full = [i for i in range(len(grid)) if len({r[i] for r in rows}) > 1]
    fixed = next(
        c
        for n in (1, 2, 3, 4)
        for c in combinations(full, n)
        if len({tuple(r[q] for q in c) for r in rows}) == len(rows)
    )
    assert plan["success"] == len(rows)
    work = []
    while True:
        z = decide(p)
        q = z["next"]
        if q is None:
            break
        x, y = grid[q]
        work.append([x, y])
        p["observations"].append([q, x * y])
        p["budget"] -= 1
    verified = search(scratch, base, lessons=lessons + [[a, b, a * b] for a, b in work])
    assert verified["signatures"] == 1
    strategies = dict(
        optimal=dict(
            probes=work,
            total=plan["cost_sum"],
            success=plan["success"],
            fixed=[grid[q] for q in fixed],
        )
    )
    # Construct the smaller expression independently and qualify in a second repository.
    simple = call(
        db.parent / "plain",
        "search",
        **dict(base, lessons=lessons, guard=False, small=True, commit=True),
    )
    controls["simple_qualified"] = verify(
        db.parent / "plain",
        simple["pin"],
        1,
        list(product(range(7, 23), repeat=2)),
        lambda x, y: x * y,
    )
    assert controls["simple_qualified"]["failed"] == 0
    for pol in ["fixed", "random", "random_informative", "split"]:
        lengths = []
        for j in range(16 if "random" in pol else 1):
            rng = random.Random(234 + j)
            obs = lessons.copy()
            left = remaining.copy()
            while len(obs) < 7:
                s = search(scratch, base, lessons=obs)
                if s["signatures"] == 1:
                    break
                if pol == "split":
                    x, y = s["next"]
                elif pol == "random_informative":
                    x, y = rng.choice(s["distinguishing"])
                elif pol == "fixed":
                    x, y = left[0]
                else:
                    x, y = rng.choice(left)
                left.remove((x, y))
                obs.append([x, y, x * y])
            s = search(scratch, base, lessons=obs)
            lengths.append([len(obs) - 4, s["signatures"]])
        strategies[pol] = lengths
    strategies["exhaustive"] = search(
        scratch, base, lessons=[[x, y, x * y] for x, y in grid]
    )["signatures"]
    return dict(
        chain=primary,
        withdrawal=dict(
            pin=no_base["pin"], restored=restored["pin"], cases=tests, beyond=beyond
        ),
        controls=controls,
        investigation=strategies,
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        print(json.dumps(campaign(Path(d) / "model"), indent=2))
