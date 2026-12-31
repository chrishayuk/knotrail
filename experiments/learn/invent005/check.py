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
        input=json.dumps(
            dict(op="inline" if mode == "inline" else "hierarchy", query=q)
        ).encode()
        + b"\n",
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
if mode == "single":
    tasks = tasks[-2:-1]
lessons = [[fn(x, y) for x, y in panel] for name, fn, pts in tasks]
path = Path(db + ".json")
if not path.exists():
    fitted = (
        call(kind="study", tasks=lessons)
        if mode in ("study", "inline")
        else call(kind="online", tasks=lessons, promote=mode in ("reuse", "single"))
    )
    path.write_text(json.dumps(fitted, indent=2) + "\n")
data = json.loads(path.read_text())
print(data["us"], flush=True)

if mode == "inline":
    for (name, fn, pts), y, s in zip(tasks, lessons, data["steps"], strict=True):
        s["name"] = name
        if "root" not in s:
            print(name, "no match")
            continue

        def run(p):
            return call(kind="read", pin=data["pin"], root=s["root"], inputs=p)[
                "answers"
            ]

        train = run(panel)
        assert [a for a, w in train] == y and sum(w for a, w in train) == s["cost"]
        ans = run(pts)
        assert ans == run(pts)
        s["audit"] = dict(
            correct=sum(z == fn(x, y) for (z, w), (x, y) in zip(ans, pts, strict=True)),
            n=len(pts),
            refused=sum(z is None for z, w in ans),
            visits=sum(w for z, w in ans),
        )
        print(name, s["cost"], s["audit"])
    Path(db + ".measured").write_text(json.dumps(data, indent=2) + "\n")
    sys.exit(0)


def audit(arm, target, truth, pts):
    if "root" not in arm:
        assert arm["matches"] == 0
        return None

    def read(points, **kw):
        return call(kind="read", pin=data["pin"], root=arm["root"], inputs=points, **kw)

    train = read(panel)["answers"]
    assert [a[0] for a in train] == target
    assert sum(a[1] for a in train) == arm["cost"]
    r = read(pts)
    answers = r["answers"]
    correct = sum(
        a == truth(x, y) for (x, y), (a, v, c) in zip(pts, answers, strict=True)
    )
    refused = sum(a is None for a, v, c in answers)
    cuts = []
    for dep in r["dependencies"]:
        blocked = read(pts, cut=dep)["answers"]
        used = [any(evt[2] == dep for evt in calls) for a, v, calls in answers]
        for use, orig, now in zip(used, answers, blocked, strict=True):
            if use:
                assert now[0] is None
            else:
                assert now == orig
        cuts.append([dep, sum(used)])
    assert r == read(pts)
    return dict(
        n=len(pts),
        correct=correct,
        refused=refused,
        visits=sum(v for a, v, c in answers),
        calls=sum(len(c) for a, v, c in answers),
        cuts=cuts,
        first=answers[0],
        state=r["content"],
    )


for m in data["modes"]:
    print(m["mode"])
    for (name, fn, pts), y, s in zip(tasks, lessons, m["steps"], strict=True):
        s["name"] = name
        for arm in ["selected", "primitive", "direct", "expanded"]:
            if arm in s:
                s[arm]["audit"] = audit(s[arm], y, fn, pts)
        result = s["selected"]
        print(
            name,
            s["stage"],
            result.get("bodies"),
            result.get("cost"),
            (result.get("audit") or {}).get("correct"),
            s.get("cumulative_visits"),
            flush=True,
        )
Path(db + ".measured").write_text(json.dumps(data, indent=2) + "\n")
