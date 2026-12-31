"""Falsification controls using independent exhaustive and cold results."""

from pathlib import Path
import sys
import json

work = Path(sys.argv[1])


def rows(arm):
    return json.loads((work / (arm + ".json")).read_text())


summary = {}
main = rows("adaptive-1")
complete = rows("fixed-14")
for arm in ["adaptive-1", "fixed-1", "fixed-14", "extend-1", "wide-1"]:
    data = rows(arm)
    steps = data["steps"]
    scores = [r["selected"] for r in steps if r["selected"]]
    shifted = steps[12:]
    summary[arm] = dict(
        pin=data["pin"],
        solved=len(scores),
        tasks=len(steps),
        search=data["visits"],
        probes=sum(r.get("probes", 0) for s in steps for r in s["alternatives"]),
        cases=sum(s["held"]["cases"] for s in scores),
        correct=sum(s["held"]["correct"] for s in scores),
        shifted=[r["name"] for r in shifted if r["selected"]],
        held_visits=sum(s["held"]["visits"] for s in scores),
    )
proof = []
recoverable = []
for case, full in zip(main["steps"], complete["steps"], strict=True):
    assert case["name"] == full["name"]
    if case["original"] == "impossible_projection":
        assert not full["selected"] and full["original"] == "exhausted"
        proof.append(case["name"])
    elif case["original"] == "budget" and full["selected"]:
        recoverable.append(case["name"])
assert "challenge" in proof
assert "hard" in recoverable
assert main["steps"][11]["selected"]["held"]["correct"] == 100
assert not main["steps"][11]["selected"]["shared"]
for i in (12, 16):
    s = main["steps"][i]
    assert s["selected"]["shared"]
    assert any(
        not r["details"]["shared"]
        and r["held"]["correct"] == 100
        and r["held"]["visits"] > s["selected"]["held"]["visits"]
        for r in s["alternatives"]
        if "details" in r
    )
summary["proved_outside_original"] = proof
summary["recovered_with_more_search"] = recoverable
assert summary["adaptive-1"]["pin"] == summary["wide-1"]["pin"]
assert summary["adaptive-1"]["search"] > summary["wide-1"]["search"]
assert summary["adaptive-1"]["probes"] < summary["wide-1"]["probes"]
assert main["steps"][13]["selected"]["shared"] is False
assert main["steps"][13]["selected"]["cost"] == min(
    item["details"]["cost"]
    for item in main["steps"][13]["alternatives"]
    if "details" in item
)
cheap = [
    item["details"]
    for item in main["steps"][13]["alternatives"]
    if "details" in item
    and item["details"]["repeated"]
    and item["details"]["transform"] is None
]
assert len(cheap) == 2 and {c["shared"]: c["cost"] for c in cheap} == {
    False: 2499,
    True: 2548,
}
assert main["steps"][11]["selected"]["cuts"] == [[11790, 100]]
print(json.dumps(summary, indent=2))
