"""Synthetic labels and independent scorer. No model decisions here."""

from itertools import product
import json
from pathlib import Path
from subprocess import check_output
import sys

binary, db, strategy, budget = sys.argv[1:]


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
fit = call(kind="adaptive", strategy=strategy, budget=int(budget), tasks=lessons)
Path(db + ".raw").write_text(json.dumps(fit, indent=2))
us = fit.pop("us")
print("time", us, "visits", fit["visits"], file=sys.stderr)
for (name, fn, held), y, row in zip(tasks, lessons, fit["steps"], strict=True):
    row["name"] = name
    selected = row["selected"]
    print(
        name,
        row["original"],
        row["reason"],
        (selected or {}).get("shared"),
        file=sys.stderr,
    )
    if not selected:
        continue

    def read(root, points, cut=None):
        return call(kind="read", pin=fit["pin"], root=root, inputs=points, cut=cut)

    def check(r):
        root = r["root"]
        train = read(root, panel)
        assert [x[0] for x in train["answers"]] == y, (name, r)
        assert sum(x[1] for x in train["answers"]) == r["cost"], (name, r)
        a = read(root, held)
        assert a == read(root, held)
        if "shared" in r:
            assert a["ordered"] == r["ordered"]
            assert (a["ordered"][1] == a["ordered"][-1] and len(a["ordered"]) > 2) == r[
                "shared"
            ]
        return {
            "correct": sum(
                x[0] == fn(*p) for p, x in zip(held, a["answers"], strict=True)
            ),
            "cases": len(held),
            "refused": sum(x[0] is None for x in a["answers"]),
            "visits": sum(x[1] for x in a["answers"]),
        }

    selected["held"] = check(selected)
    root = selected["root"]
    warm = read(root, held)
    selected["cuts"] = [
        [d, sum(r[0] is None for r in read(root, held, d)["answers"])]
        for d in warm["dependencies"]
    ]
    assert warm == read(root, held)
    for r in row["alternatives"]:
        if "root" in r:
            r["held"] = check(r["details"])
print(json.dumps(fit, indent=2))
