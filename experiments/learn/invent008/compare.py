"""Read-only comparison. Qualify every output before counting a task."""

from pathlib import Path
import sys
import json

root = Path(sys.argv[1])
report = {}
rows = {}
for arm in ("main", "fresh", "split", "loops", "sets", "setsfresh", "setsnofeedback"):
    data = json.loads((root / (arm + ".json")).read_text())
    steps = data["steps"]
    rows[arm] = {s["name"]: s["selected"] for s in steps if s["selected"]}
    tests = [s["held"] for s in rows[arm].values()]
    report[arm] = dict(
        pin=data["pin"],
        tasks=len(steps),
        fits=len(tests),
        complete=sum(s["correct"] == s["cases"] for s in tests),
        correct=sum(s["correct"] for s in tests),
        cases_on_fits=sum(s["cases"] for s in tests),
        refused=sum(s["refused"] for s in tests),
        held_work=sum(s["work"] for s in tests),
        attempts=data["base_attempts"]
        + sum(s.get("work", {}).get("tried", 0) for s in steps),
        original_visits=data["base_visits"],
        edit_visits=data["edit_visits"],
        visits=data["visits"],
        probes=sum(s["probes"] for s in steps),
    )
    if arm == "sets":
        nested, undo = data["nested"]
        assert any(
            t["target_errors"] == 0 and t["sibling_errors"] == 42
            for t in nested["trials"]
        )
        assert (
            nested["selected"]["body"] == undo["selected"]["body"] != nested["original"]
        )
        assert nested["selected"]["route"] == "duplicate_redirect"
        assert undo["selected"]["route"] == "substitute"
        split, merge = data["edits"]
        assert split["selected"]["route"] == "duplicate_redirect"
        assert merge["selected"]["route"] == "share"
        assert merge["selected"]["body"] == split["original"]
        assert any(
            t["target_errors"] == 0 and t["sibling_errors"] == 30
            for t in split["trials"]
        )
        assert split["trials"][-1]["sibling_errors"] == 0
        assert all(s["correct"] == s["cases"] for s in split["held"])
        assert (
            len({data["pin"], split["selected"]["pin"], merge["selected"]["pin"]}) == 3
        )
assert rows["main"]["challenge"]["held"]["correct"] == 100
assert rows["main"]["double_branch"]["held"]["correct"] == 100
assert rows["main"]["fifth"]["held"]["correct"] == 100
assert rows["main"]["multiply_twice"]["held"]["refused"] == 10
assert rows["fresh"]["double_branch"]["held"]["refused"] == 10
assert rows["split"]["double_branch"]["held"]["refused"] == 10
assert rows["sets"]["outside"]["held"]["correct"] == 256
assert rows["sets"]["outside"]["example"][2][-1]["feedback"]
assert rows["sets"]["outside"]["example"][2][-1]["local"] == 8
assert rows["setsnofeedback"]["outside"]["held"]["correct"] == 227
assert rows["sets"]["propagate"]["held"]["correct"] == 221
assert report["main"]["pin"] == report["loops"]["pin"]
assert [1000006, 100] in rows["main"]["challenge"]["cuts"]
assert [1000006, 100] in rows["main"]["double_branch"]["cuts"]
assert rows["main"]["multiply_twice"]["refused_inputs"] == [
    [16, j] for j in range(7, 17)
]
print(json.dumps(report, indent=2))
