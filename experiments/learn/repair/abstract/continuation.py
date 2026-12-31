"""Secondary intervention after handoff discovery. Fit from endpoint targets only."""

import json, shutil
from bindings import D as source, B, ask, I, train, test, pairs, pin
import bindings

(source / "roles.json").write_text(
    json.dumps(bindings.out, indent=2, sort_keys=True) + "\n"
)
D = source / "extension"
D.mkdir()
shutil.copyfile(source / "library", D / "library")
# A separate graph branch preserves every previous library pin.


def invoke(**req):
    return ask([I, D / "library"], **req)


z = invoke(
    op="search",
    pin=pin,
    lessons=[[a, b, b if a == 1 else 0] for a, b in pairs],
    pool=pairs,
    depth=1,
    loops=False,
    guard=False,
    small=True,
    commit=True,
)
new = invoke(op="promote", pin=z["pin"], id=3, enabled=True)["pin"]
res = dict(gate=z["search"]["definition"], library=new)


# Supply a restricted six-port observer. For a particular object, report
# its destination if it travelled or 0 if retained. One distractor.
def task(row):
    r, t = row
    return [[r[i] for i in (8, 10, 11, 12, 13, 15)], r[15] if t else 0]


for name, ids, calls in [
    ("short", [1, 3], 3),
    ("equality", [1], 4),
    ("gate", [3], 4),
    ("both", [1, 3], 4),
]:
    cmd = [B, D / "library", D / name]
    m = ask(
        cmd,
        op="fit",
        lessons=list(map(task, train)),
        ids=ids,
        source=new,
        calls=calls,
        depth=3,
        limit=5000000,
    )
    assert ask(cmd, op="read", pin=m["pin"]) == m
    result = res[name] = dict(fit=m)
    x, y = zip(*map(task, test))

    def run(**opts):
        return ask(cmd, op="audit", rows=x, pin=m["pin"], **opts)

    p = run()
    result.update(
        work=p["work"],
        cached=p["cached"],
        correct=sum(a == b for a, b in zip(p["answers"], y)),
        refused=p["answers"].count(None),
    )
    if m["matches"]:
        result["cuts"] = [run(cut=i)["answers"].count(None) for i in ids]
        assert run() == p
print(json.dumps(res, indent=2, sort_keys=True))
