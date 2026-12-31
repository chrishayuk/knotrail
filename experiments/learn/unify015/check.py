"""Cold-process conformance. Python defines small fixtures and an independent oracle only."""

from pathlib import Path
import itertools, json, os, shutil, subprocess, tempfile

A = Path(
    os.environ.get(
        "A", Path.home() / "chris-source/knotrail-learn-qualification/LEARN-INVENT-001"
    )
)
worker = Path(os.environ["WORKER"])
tmp = Path(tempfile.mkdtemp())


def ask(cmd, o, ok=True):
    r = json.loads(subprocess.check_output(cmd, input=json.dumps(o).encode()))
    assert r["ok"] == ok, str(r)[:250]
    return r


def invent(**req):
    return ask([A / "bin/invent", tmp / "g"], req)


def run(name, op, ok=True, **args):
    return ask([worker, tmp / "g", tmp / name], dict(op=op, **args), ok)


def fit(name, lessons, ok=True, **opts):
    o = dict(source=pin, ids=[1], calls=3, depth=3, limit=2000000, lessons=lessons)
    o.update(opts)
    r = run(name, "fit", ok, **o)
    if ok:
        assert run(name, "read", pin=r["pin"]) == r
    else:
        assert not (tmp / name).exists()
    return r


pairs = list(itertools.product(range(4), repeat=2))
first = invent(
    op="search",
    pin=None,
    lessons=[[a, b, int(a == b)] for a, b in pairs],
    pool=pairs,
    depth=1,
    loops=False,
    guard=False,
    small=True,
    commit=True,
)
assert first["search"]["definition"] == "eq(x,y)"
pin = first["pin"]
fit("hidden", [[[1, 1], 1]], False)
pin = invent(op="promote", pin=pin, id=1, enabled=True)["pin"]


def truth(x):
    return int((x[0] == x[1]) == (x[2] == x[3]))


def eqtree(t, x):
    return x[t] if type(t) == int else int(eqtree(t[1], x) == eqtree(t[2], x))


def enum(k, d):
    if k == 0:
        yield from range(4)
    elif d:
        for j in range(k):
            for l in enum(j, d - 1):
                for r in enum(k - 1 - j, d - 1):
                    yield [1, l, r]


xs = list(itertools.product(range(3), repeat=4))
lessons = [[x, truth(x)] for x in xs]
audit = []
for d in (1, 2, 3):
    r = fit("eq" + str(d), lessons, depth=d)
    all_trees = [t for k in range(1, 4) for t in enum(k, d)]
    assert len(all_trees) == r["work"]["trials"]
    oracle = [t for t in all_trees if all(eqtree(t, x) == y for x, y in lessons)]
    assert oracle == r["expressions"]
    assert len(set(r["roots"])) == r["matches"] == len(oracle)
    new = list(itertools.product([-11, 4, 23, 42], repeat=4))
    p = run("eq" + str(d), "predict", pin=r["pin"], rows=new)
    assert p["answers"] == ([truth(x) for x in new] if oracle else [None] * len(new))
    audit.append([d, r["pin"], r["work"], len(oracle), p["work"]])
key = r["pin"]
cut = run("eq3", "predict", pin=key, rows=new, cut=1)
assert set(cut["reason"]) == {"refusal"} and not any(cut["answers"])
assert run("eq3", "predict", pin=key, rows=new) == p
for args in [
    dict(rows=[[1]]),
    dict(rows=new, targets=[]),
    dict(rows=new, cut=0),
    dict(rows=new * 3),
]:
    run("eq3", "predict", False, pin=key, **args)
a = fit("tie", [[[2, 2], 1]], calls=1)
t = run("tie", "predict", pin=a["pin"], rows=[[3, 5], [5, 5]])
assert t["answers"] == [None, 1] and t["reason"] == ["disagree", "agree"]
assert fit("small", lessons, False, limit=10)["error"] == "trial_limit"
assert fit("cap", [[[1] * 16, 1]], False)["error"] == "match_limit"
assert fit("none", [[[1, 2], 0], [[1, 2], 1]])["matches"] == 0
maximal = fit("large", [[[i] * 16, 1] for i in range(512)], calls=1)
assert maximal["matches"] == 256
assert (
    run("large", "predict", pin=maximal["pin"], rows=[[9] * 16] * 512)["answers"]
    == [1] * 512
)
full = fit("height", [[[1], 1]], depth=3, calls=7)
assert full["matches"] == 25 and full["work"]["trials"] == 25
pin = invent(op="promote", pin=pin, id=1, enabled=False)["pin"]
assert "stale" in run("eq3", "read", False, pin=key)["error"]
(tmp / "g").rename(tmp / "eqlib")
shutil.copyfile(A / "model/graph", tmp / "g")
pin = json.loads((A / "model/training.json").read_text())["library"]["parent"]
r = fit("two", [[[2, 2], 4]], ids=[2, 1], depth=1, calls=1)
assert r["matches"] == 8
p = run("two", "predict", pin=r["pin"], rows=[[2, 3], [2, 2]])
assert p["answers"] == [None, 4]
r = fit("product", [[[2, 3], 6], [[3, 4], 12]], calls=1)
p = run("product", "predict", pin=r["pin"], rows=[[0, 2], [2, 129], [5, 9]])
assert p["answers"] == [0, None, 45] and p["reason"] == ["agree", "refusal", "agree"]
r = fit("power", [[[2, 3], 8], [[3, 2], 9]], ids=[2], calls=1)
p = run("power", "predict", pin=r["pin"], rows=[[2, 0], [2, 6]], cut=1)
assert p["answers"] == [1, None]
assert run("power", "predict", pin=r["pin"], rows=[[2, 0], [2, 6]])["answers"] == [
    1,
    64,
]
print(
    json.dumps(
        dict(
            eq=audit,
            agreement=t["reason"],
            large=maximal["work"],
            full=full["matches"],
            upstream_cut=p["answers"],
        ),
        indent=2,
    )
)
