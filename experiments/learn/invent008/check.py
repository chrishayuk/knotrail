"""Synthetic labels and independent scorer. No model decisions here."""

from itertools import product
import json
from pathlib import Path
from subprocess import check_output
import sys

binary, db, mode = sys.argv[1:]


def call(**q):
    result = json.loads(
        check_output(
            [binary, db], input=json.dumps(dict(op="hierarchy", query=q)).encode()
        )
    )
    assert result["ok"], result
    return result


panel = list(product(range(7), repeat=2))
square = list(product(range(7, 17), repeat=2))
power = list(product(range(2, 8), range(7, 11)))
tasks = [
    ("sum", lambda x, y: x + y, square),
    ("product", lambda x, y: x * y, square),
    ("power", pow, power),
    ("square_times", lambda x, y: x * x * y, square),
    ("square_plus", lambda x, y: x * x + y, square),
    ("factor", lambda x, y: x**3 + x * y, square),
    ("cubes", lambda x, y: x**3 + y**3, square),
    ("paired_powers", lambda x, y: x**y + y**x, power),
    ("mixed", lambda x, y: x**y + x * y, power),
    ("reverse_product", lambda x, y: x * y * y, square),
    ("cross", lambda x, y: x**y + x * x * y, power),
    ("challenge", lambda x, y: x**4 + x * x * y + y**3, square),
    ("double_branch", lambda x, y: 2 * x**4 + x * x * y + y**3, square),
    ("double_linear", lambda x, y: 2 * x + x * x * y + y**3, square),
    ("third", lambda x, y: x**3 + x * y * y + x**2, square),
    ("rotate", lambda x, y: y**4 + x * y * y - x**3, square),
    ("multiply_twice", lambda x, y: 2 * x * x * y * y + x**3 + y**3, square),
    ("fifth", lambda x, y: x**5 + y**3, square),
    ("exception", lambda x, y: x * y + int((x, y) == (2, 3)), square),
    ("geometric", lambda x, y: 2**x + y, square),
    ("affine", lambda x, y: x**2 + 3 * y + 2, square),
    ("hard", lambda x, y: (x + 1) ** y, power),
]
lessons = [[f(x, y) for x, y in panel] for _, f, _ in tasks]
sets = mode.startswith("sets")
if sets:
    # Members of an ordered finite universe encoded as masks. No arithmetic labels.
    fresh = [
        (x, y)
        for x in (0, 1, 2, 3, 5, 7, 8, 11, 17, 26, 48, 65, 93, 128, 160, 244)
        for y in (7, 8, 10, 15, 16, 19, 27, 32, 56, 85, 102, 127, 128, 158, 192, 255)
    ]

    def closure(a, b):
        reachable = a & b
        for _ in range(8):
            reachable |= (reachable << 1) & b
        return reachable

    def outside(a, b):
        # The initial source can propagate into the permitted set once.
        reachable = a
        for _ in range(8):
            reachable = (reachable | reachable << 1) & b
        return reachable

    def gate(a, b):
        return b if a else 0

    def swap(a, b):
        return a if b else 0

    tasks = [
        ("one", gate, fresh),
        ("two", gate, fresh),
        ("union", lambda a, b: a | b, fresh),
        ("exclusive", lambda a, b: a ^ b, fresh),
        ("propagate", closure, fresh),
        ("branch_chain", lambda a, b: b if a & ~b else 0, fresh),
        ("overlap", lambda a, b: a if a & b else 0, fresh),
        ("outside", outside, fresh),
    ]
    lessons = [[f(x, y) for x, y in panel] for _, f, _ in tasks]
fit = call(
    kind="editfit",
    sets=sets,
    promote=mode not in ("fresh", "setsfresh"),
    share=mode != "split",
    tasks=lessons,
    feedback=mode in ("sets", "setsfresh", "loops"),
)
Path(db + ".raw").write_text(json.dumps(fit, indent=2))
print(mode, fit.pop("us"), fit["visits"], file=sys.stderr)


def read(pin, root, points, cut=None):
    return call(kind="read", pin=pin, root=root, inputs=points, cut=cut)


def qualify(pin, root, points, fn):
    a = read(pin, root, points)
    assert read(pin, root, points) == a
    return dict(
        cases=len(points),
        correct=sum(
            r[0] == fn(*xy) for xy, r in zip(points, a["answers"], strict=True)
        ),
        refused=sum(r[0] is None for r in a["answers"]),
        work=sum(r[1] for r in a["answers"]),
    )


pin = fit["pin"]
for (name, fn, held), t, step in zip(tasks, lessons, fit["steps"], strict=True):
    step["name"] = name
    winner = step["selected"]
    if not winner:
        print(name, "miss", file=sys.stderr)
        continue
    root = winner["root"]
    teach = read(pin, root, panel)
    assert [r[0] for r in teach["answers"]] == t
    assert sum(r[1] for r in teach["answers"]) == winner["cost"], (name, winner)
    winner["held"] = qualify(pin, root, held, fn)
    print(name, winner["held"], file=sys.stderr)
    if name in ("challenge", "double_branch", "multiply_twice", "outside", "propagate"):
        snapshot = read(pin, root, held)
        winner["refused_inputs"] = [
            p for p, r in zip(held, snapshot["answers"], strict=True) if r[0] is None
        ]
        winner["example"] = read(pin, root, [[1, 255] if sets else [16, 7]])["answers"][
            0
        ]
    if step["route"] == "edits":
        winner["cuts"] = []
        for dep in teach["dependencies"]:
            if dep >= 1000000 and name not in ("challenge", "double_branch"):
                continue
            cut = read(pin, root, held, dep)
            winner["cuts"].append([dep, sum(v[0] is None for v in cut["answers"])])
        assert read(pin, root, panel) == teach
if sets and mode == "sets":
    first, second = [step["selected"]["root"] for step in fit["steps"][:2]]
    initial = [read(pin, root, fresh) for root in [first, second]]
    assert initial[0]["body"] == initial[1]["body"]

    def revise(base, law):
        return call(
            kind="specialise", pin=base, root=second, answers=[law(*p) for p in panel]
        )

    split = revise(pin, swap)
    assert split["selected"]["route"] == "duplicate_redirect", split
    new = split["selected"]["pin"]
    split["held"] = [
        qualify(new, first, fresh, gate),
        qualify(new, second, fresh, swap),
    ]
    assert all(r["correct"] == len(fresh) for r in split["held"])
    assert [read(pin, r, fresh) for r in (first, second)] == initial
    stale = json.loads(
        check_output(
            [binary, db],
            input=json.dumps(
                dict(
                    op="hierarchy",
                    query=dict(
                        kind="specialise",
                        pin=pin,
                        root=second,
                        answers=[gate(*p) for p in panel],
                    ),
                )
            ).encode(),
        )
    )
    assert stale == dict(ok=False, error="stale revision")
    merge = revise(new, gate)
    assert merge["selected"]["route"] == "share"
    joined = merge["selected"]["pin"]
    recombined = [read(joined, r, fresh) for r in [first, second]]
    for a, b in zip(initial, recombined, strict=True):
        assert a["body"] == b["body"] and a["answers"] == b["answers"]
    for (_, fn, held), s in zip(tasks, fit["steps"], strict=True):
        selected = s["selected"]
        if selected:
            # Only the second changed. Verify all sibling outputs and work.
            if selected["root"] != second:
                before = read(pin, selected["root"], held)
                after = read(new, selected["root"], held)
                assert before["answers"] == after["answers"]
    fit["edits"] = [split, merge]
    # A callee also used inside a previously committed graph.
    main, nested = [s["selected"]["root"] for s in fit["steps"][2:4]]
    base = read(joined, main, fresh)
    saved = read(joined, nested, fresh)
    assert base["body"] in saved["dependencies"]
    isolated = call(
        kind="specialise", pin=joined, root=main, answers=[x & y for x, y in panel]
    )
    assert isolated["selected"]["route"] == "duplicate_redirect", isolated
    revised = isolated["selected"]["pin"]
    assert read(revised, nested, fresh)["answers"] == saved["answers"]
    restored = call(
        kind="specialise", pin=revised, root=main, answers=[x | y for x, y in panel]
    )
    assert restored["selected"]["route"] == "substitute"
    final = restored["selected"]["pin"]
    assert read(final, nested, fresh)["answers"] == saved["answers"]
    assert read(final, main, fresh)["body"] != base["body"]
    assert base["body"] in read(final, nested, fresh)["dependencies"]
    isolated["held"] = qualify(revised, main, fresh, lambda a, b: a & b)
    restored["held"] = qualify(final, main, fresh, lambda a, b: a | b)
    assert isolated["held"]["correct"] == restored["held"]["correct"] == len(fresh)
    fit["nested"] = [isolated, restored]
print(json.dumps(fit, indent=2))
