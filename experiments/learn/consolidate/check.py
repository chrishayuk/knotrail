"""Independent client. Each command cold, no imported model code."""
import itertools
import json
from pathlib import Path
import subprocess
import sys
import tempfile

invent, consolidate = sys.argv[1:]
grid = list(itertools.product(range(7), repeat=2))
with tempfile.TemporaryDirectory() as tmp:
    db = Path(tmp) / "graph"
    def call(exe=invent, fail=False, **kwargs):
        out = json.loads(subprocess.check_output([exe,db], input=json.dumps(kwargs).encode()))
        assert bool(out["ok"]) != fail, out
        return out

    def fit(parent, law, loops=False, depth=2):
        return call(op="search",pin=parent,lessons=[[x,y,law(x,y)] for x,y in grid],
                    pool=grid,loops=loops,guard=loops,depth=depth,small=False,commit=True)["pin"]

    def promote(parent,id,enabled=True):
        return call(op="promote",pin=parent,id=id,enabled=enabled)["pin"]

    a = fit(None,lambda x,y:x*y, True)
    b = fit(promote(a,1),lambda x,y:x**y, True)
    c = fit(promote(promote(b,1,False),2),lambda x,y:x**3+y)
    d = fit(promote(promote(c,2,False),3),lambda x,y:x**3+y+1)
    history = [dict(id=3, inputs=list(itertools.product(range(12,19),range(7)))),dict(id=4,inputs=[[12,2],[13,7]])]
    restricted = call(consolidate,pin=d,history=history,horizon=100000,commit=True)
    assert not restricted["eligible"] and not restricted["adopted"],restricted
    pin = promote(d,1)
    before = call(op="read",pin=pin)
    def try_plan(horizon,commit):
        return call(consolidate,pin=pin,history=history,horizon=horizon,commit=commit)
    withheld = call(consolidate,pin=d,history=history,horizon=100000,commit=False,fail=True)
    assert withheld["error"]=="stale pin"
    assert call(consolidate,pin=pin,history=[],horizon=1,commit=True,fail=True)
    assert call(consolidate,pin=pin,history=history,horizon=1,commit=True,labels=[],fail=True)
    skip = try_plan(1,True)
    assert skip["candidates"] == 0 and not skip["adopted"]
    preview = try_plan(100000,False)
    assert preview["would_adopt"] and preview["target"]==3,preview
    assert call(op="read",pin=pin)==before
    short = try_plan(preview["break_even_replays"]-1, True)
    assert not short["adopted"] and short["forecast_net"]<0, short
    assert any(r["decision"]=="cannot_repay" for r in short["rounds"])
    exact = try_plan(preview["break_even_replays"], False)
    assert exact["would_adopt"] and exact["forecast_net"]>0
    commit = try_plan(100000, True)
    assert commit["adopted"] and commit["pin"]==preview["candidate_pin"]
    assert commit["planning_visits"] == sum(commit["cost"].values())
    assert commit["forecast_net"]>0
    assert commit["rounds"]==preview["rounds"]
    assert call(consolidate,pin=pin,history=history,horizon=1,commit=True,fail=True)["error"]=="stale pin"
    new = commit["pin"]
    after = call(op="read",pin=new)
    assert call(op="read",pin=pin)==before
    held = list(itertools.product(range(7,12),range(7)))
    totals = []
    for i,(old,revised) in enumerate(zip(before["definitions"],after["definitions"],strict=True),1):
        assert old["eligible"]==revised["eligible"] and old["lessons"]==revised["lessons"]
        lhs,rhs = [call(op="predict",pin=p,id=i,inputs=held)["answers"] for p in (pin,new)]
        assert all(l==r and l is not None for (l,_),(r,_) in zip(lhs,rhs))
        totals.append([sum(n for _,n in answers) for answers in [lhs,rhs]])
    assert totals[3][0]>totals[3][1]
    child=fit(new,lambda x,y:x**3+y+2)
    assert "apply(" in call(op="read",pin=child)["definitions"][4]["body"]
    assert [z for z,_ in call(op="predict",pin=child,id=5,inputs=held)["answers"]]==[x**3+y+2 for x,y in held]
    print(json.dumps(dict(withheld_candidates=restricted["candidates"],short_candidates=short["candidates"],short_visits=short["planning_visits"],held_count=len(held), held_visits=totals,child=child,receipt=commit),indent=2,sort_keys=True))
