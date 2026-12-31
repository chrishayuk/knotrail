"""Isolated post-study control for transferring a graph edit, including a bad offer."""

import subprocess, json, itertools, sys, shutil
from pathlib import Path

binary, work = sys.argv[1], Path(sys.argv[2]).resolve()


def call(db, kind, **kw):
    v = json.loads(
        subprocess.check_output(
            [binary, work / db],
            input=json.dumps(
                dict(op="hierarchy", query=dict(kind=kind, **kw))
            ).encode(),
        )
    )
    assert v["ok"], v
    return v


train = list(itertools.product(range(7), repeat=2))
held = list(itertools.product(range(11, 27), range(39, 55)))
gate = lambda a, b: b if a else 0
minus = lambda a, b: a & ~b
meet = lambda a, b: a & b


def examples(fn):
    return [fn(a, b) for a, b in train]


def setup(name, fn):
    return call(
        name,
        "editfit",
        tasks=[examples(fn)] * 2,
        sets=True,
        feedback=False,
        share=True,
        promote=True,
    )["pin"]


def teach(name, new):
    pin = setup(name, gate)
    trial = call(name, "specialise", pin=pin, root=2, answers=examples(new))
    assert trial["selected"]["route"] == "duplicate_redirect"
    prog = call(name, "capture", pin=trial["selected"]["pin"], root=2)
    return dict(path=str(work / name), pin=prog["pin"], program=prog["program"]), dict(
        program=prog, trial_visits=trial["visits"], tried=len(trial["trials"])
    )


flip, source = teach("ports", lambda a, b: gate(b, a))
other, decoy = teach("other", meet)
assert source["program"]["ports"] == [1, 0] and source["program"]["operator"] == ""
start = setup("target", minus)
results = dict(source=source, decoy=decoy)
for world, goal in [("transfer", lambda a, b: minus(b, a)), ("misleading", meet)]:
    group = {}
    for label, prior in [("fresh", None), ("inherited", flip), ("other", other)]:
        db = world + label
        shutil.copyfile(work / "target", work / db)
        r = call(
            db, "specialise", pin=start, root=2, answers=examples(goal), prior=prior
        )
        assert r["selected"]
        end = r["selected"]["pin"]
        for pin, root, fn in [(start, 2, minus), (end, 2, goal), (end, 1, minus)]:
            a = call(db, "read", pin=pin, root=root, inputs=held)
            assert a == call(db, "read", pin=pin, root=root, inputs=held)
            assert all(t[0] == fn(*x) for t, x in zip(a["answers"], held, strict=True))
        group[label] = dict(
            first=r["trials"][0],
            selected=r["selected"],
            visits=r["visits"],
            tried=len(r["trials"]),
            held=len(held),
        )
    assert len({r["selected"]["pin"] for r in group.values()}) == 1
    results[world] = group
assert results["transfer"]["inherited"]["selected"]["route"] == "transferred"
assert results["misleading"]["inherited"]["first"]["target_errors"] > 0
print(json.dumps(results, indent=2))
