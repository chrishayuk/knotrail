"""Scientific regression gates for the frozen generated worlds."""

import json
from investigate import cold
import sys
from pathlib import Path

out = Path(sys.argv[1])


def read(name):
    return json.loads((out / (name + ".json")).read_bytes())


a = read("investigate")
assert a["many"]["worker"]["queries"] == 72 and a["many"]["worker"]["complete"] == 8
for name, n in [("zero", 13), ("maths", 8), ("lexical", 8)]:
    group = a["transfer"][name]
    assert group["results"]["worker"]["alternatives"]["complete"] == n
assert a["transfer"]["zero"]["final"] == "no_distinguishing_probe"
assert a["transfer"]["zero"]["results"]["worker"]["supplied"]["survivors"] == 4
d = read("discovery")
assert d["discovery"]["summary"]["worker"]["complete"] == 164
assert d["corners"]["normal"]["results"]["worker"]["complete"] == 64
assert d["corners"]["inaccessible"]["stop"] == "no_distinguishing_probe"
assert d["corners"]["expensive"]["stop"] == "budget"
assert len(d["integrated"]) == 15 and sum(r["held"] for r in d["integrated"]) == 848
assert all(
    r["retained"] == 64 and not r["newest_reverse_correct"] for r in d["integrated"]
)
q = read("qualification")
assert q["composition"]["rows"] == 64
assert q["references"]["interventions"] == 1152
assert q["vocabulary"]["gains"][1]["stale"] < 0
c = read("challenge")
assert c["challenge"]["counts"]["omitted"]["broad_3"] == 164
assert c["challenge"]["counts"]["exception"]["broad_64"] < 164
assert (
    c["lifetime"]["stable/inherited_full"]["cost"]
    < c["lifetime"]["stable/fresh_full"]["cost"]
)
assert (
    c["lifetime"]["independent/inherited_full"]["cost"]
    > c["lifetime"]["independent/fresh_full"]["cost"]
)


# Keep assessor-only truth outside the accepted protocol. An inadmissible
# request must neither write a revision nor consume the single query budget.
db = out / "refusals"
panel = dict(
    rows=[[0, 0, 0], [0, 1, 1]], costs=[1, 0, 2], observations=[[0, 0]], budget=1
)
cold(db, "fit", False, panel=dict(panel, truth=[0, 0, 0]))
cold(db, "fit", False, panel=dict(panel, rows=[[0]]))
first = cold(db, "fit", panel=panel)
for q in [1, 2, 3]:
    cold(db, "append", False, pin=first["pin"], observation=[q, 0])
    assert first == cold(db, "read", pin=first["pin"])
end = cold(db, "append", pin=first["pin"], observation=[0, 0])
assert end["remaining"] == 0
print("BENCH-045–060 development checks passed")
