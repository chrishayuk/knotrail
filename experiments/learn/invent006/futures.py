"""Cold counterfactual, archive inspection and independent qualification recording."""

import json
import sys
import shutil
from pathlib import Path
from subprocess import run
from itertools import product

bin_dir, source, work = map(Path, sys.argv[1:])
work.mkdir(exist_ok=False)


def launch(cmd, payload=None, bad=False):
    p = run(
        cmd,
        input=None if payload is None else json.dumps(payload).encode() + b"\n",
        capture_output=True,
        check=False,
        cwd=work,
    )
    if bad:
        assert p.returncode != 0, p.stdout
        return p.stderr.decode().strip()
    assert p.returncode == 0, p.stderr
    ans = json.loads(p.stdout)
    assert ans.get("ok", True), ans
    return ans


def scan(db, pin, root, payload=None, bad=False):
    return launch(
        [bin_dir / "learn-inspection", db, pin, str(root)]
        + (["record"] if payload else []),
        payload,
        bad,
    )


def execute(db, pin, root, points, cut=None):
    return launch(
        [bin_dir / "transition", db],
        dict(
            op="hierarchy",
            query=dict(kind="read", root=root, pin=pin, inputs=points, cut=cut),
        ),
    )


pairs = list(product(range(2, 8), range(7, 11)))
zero = list(product(range(32), [0]))
panel = pairs + zero
rows = {}
for tag, root, pin in [
    ("single", 1, "df1073ae2afb15b8dbd40c6185715cfffcfb3b9eabd684e3dc862e23e837c09f"),
    ("reuse", 11, "5fb4795b649dd7a9ba4aa8c5dad266aaf00fce6b6680626b6dcdbe815593b186"),
    ("fixed", 11, "277c474db0c8adf81c4740033b33ab740ddb8e5de4e3e1f276e044c5de69172b"),
]:
    db = work / tag
    shutil.copyfile(source / tag, db)
    g = scan(db, pin, root)
    assert g["assessments"] == []
    plain = execute(db, pin, root, panel)
    # Identify the right branch's actual helper from the graph and live events.
    right = {e[4] for e in g["uses"] if e[0] == root and e[1] == 1}
    calls = plain["answers"][0][2]
    deps = {dep for port, owner, dep, run_event in calls if port == 1}
    assert right and len(deps) == 1
    dep = deps.pop()
    assert any(e[3] == "callee" and e[4] == dep for e in g["uses"])
    changed = execute(db, pin, root, panel, dep)
    assert plain == execute(db, pin, root, panel)

    def exact(ans):
        return [
            a == x**y + x * x * y
            for (a, w, c), (x, y) in zip(ans["answers"], panel, strict=True)
        ]

    assert all(exact(plain))
    affected = exact(changed)
    observed = [(a, w) for a, w, c in plain["answers"]]
    if tag == "single":
        reference = observed
    assert observed == reference
    cases = [
        dict(key=f"{x}/{y}", expected=x**y + x * x * y, actual=a, work=w)
        for (x, y), (a, w, c) in zip(panel, changed["answers"], strict=True)
    ]
    scope = dict(
        branch="hierarchy",
        objective="exact scalar agreement",
        protocol=f"INVENT-005 temporary execution cut on definition {dep}",
        population="ordered 24 plus 32 zero-exponent pairs",
        budget="96 instructions per activation",
        cases=cases,
    )
    assert "duplicate" in scan(
        db, pin, root, dict(scope, cases=[cases[0], cases[0]]), True
    )
    rec = scan(db, pin, root, scope)
    assert "stale" in scan(db, pin, root, scope, True)
    assert scan(db, pin, root) == g
    reopened = scan(db, rec["pin"], root)
    assert rec == reopened and rec["uses"] == g["uses"]
    assert execute(db, rec["pin"], root, panel)["answers"] == plain["answers"]
    score = rec["assessments"][0]["matched"]
    assert score["equal"] == sum(affected) and score["lost_coverage"] == len(
        panel
    ) - sum(affected)
    rows[tag] = dict(
        original=g,
        added=rec["pin"],
        scope=rec["assessments"],
        cut=dep,
        before=sum(exact(plain)),
        positive=sum(affected[:24]),
        zero=sum(affected[24:]),
        first_zero=plain["answers"][24],
        restored=True,
    )
assert [rows[k]["zero"] for k in ("single", "reuse", "fixed")] == [32, 0, 32]
print(json.dumps(rows, indent=2))
