"""Independent assessor. The worker sees scalar grids only during fitting."""

from itertools import product
import json
from pathlib import Path
from subprocess import check_output
import sys

binary, db, mode = sys.argv[1:]


def call(**q):
    raw = check_output(
        [binary, db],
        input=json.dumps(dict(op="hierarchy", query=q)).encode() + b"\n",
    )
    result = json.loads(raw)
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
]
lessons = [[fn(x, y) for x, y in panel] for name, fn, pts in tasks]
probes = []
for swap in [False, True]:
    for k in range(-3, 4):
        for form in [
            lambda a, b: (a + b) * b,
            lambda a, b: (a - b) * b,
            lambda a, b: a**b + b**2,
            lambda a, b: a * a * b + b * b * a,
            lambda a, b: a**4 + a * a * b + b**3,
            lambda a, b: 2**a + b,
            lambda a, b: a**2 + 3 * b,
            lambda a, b: (a + 1) ** b,
            lambda a, b: a * b + int(a == b),
            lambda a, b: a * b + int(a == 2 and b == 3),
        ]:
            p = [form(y, x) + k if swap else form(x, y) + k for x, y in panel]
            if p not in probes and p not in lessons:
                probes.append(p)
if mode == "transfer":
    tasks = tasks[:11]
    for a, b in [(4, 0), (3, 1), (2, 2), (1, 3), (0, 4)]:
        for sign in [1, -1]:
            tasks.append(
                (
                    f"shift_{a}_{b}_{sign}",
                    lambda x, y, a=a, b=b, sign=sign: x**a * y**b
                    + x * y * y
                    + sign * x**3,
                    square,
                )
            )
    lessons = [[fn(x, y) for x, y in panel] for name, fn, pts in tasks]
r = call(
    kind="lifetime",
    tasks=lessons,
    probes=probes if mode in ("plain", "project") else [],
    strategy="early" if mode == "transfer" else mode,
)
Path(db + ".raw").write_text(json.dumps(r, indent=2))
for (name, fn, pts), y, row in zip(tasks, lessons, r["steps"], strict=True):
    row["task"] = name
    root = (row["new"] or row["old"]).get("root")
    if not root:
        continue

    def read(inputs, **kw):
        return call(kind="read", root=root, pin=r["pin"], inputs=inputs, **kw)

    assert [x[0] for x in read(panel)["answers"]] == y
    a = read(pts)
    row["held"] = [
        len(pts),
        sum(x[0] == fn(*p) for p, x in zip(pts, a["answers"], strict=True)),
        sum(x[0] is None for x in a["answers"]),
    ]
    row["cuts"] = [
        [dep, sum(x[0] is None for x in read(pts, cut=dep)["answers"])]
        for dep in a["dependencies"]
    ]
    assert read(pts) == a
r.pop("us")
print(json.dumps(r, indent=2))
