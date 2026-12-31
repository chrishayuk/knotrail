"""Direct audit of unsealed QLM development offers. Labels in scorer only."""

from authority import assess
from chain import call
from pathlib import Path
from collections import defaultdict
import json
import tempfile
import gzip


def load(name):
    with gzip.open(f"fixtures/{name}.jsonl.gz") as f:
        return [json.loads(line) for line in f]


def study(root):
    train, test = load("fit"), load("predict")
    score = load("check")
    assert test == [{k: v for k, v in row.items() if k != "gain"} for row in score]
    gains = {(r["event"], r["offer"]): r["gain"] for r in score}
    results = {}
    for mode in ("context", "pooled"):
        db = root / mode
        r = assess(db, train, test, mode)
        ev = r["events"]
        assert len(ev) == 160 and all(not e["group_overlap"] for e in ev)
        impacts = [gains[e["event"], e["choice"]] for e in ev if e["choice"]]
        # Withdraw an individual winning offer, never relabel a sibling.
        example = next((e for e in ev if e["choice"]), None)
        controls = {}
        if example:
            args = dict(db=db, op="predict", pin=r["pin"], exe="authority")
            changed = call(
                **args,
                rows=[
                    o
                    for o in test
                    if (o["event"], o["offer"]) != (example["event"], example["choice"])
                ],
            )
            assert len(changed["events"]) == len(ev)
            assert all(
                a == b
                for a, b in zip(changed["events"], ev)
                if a["event"] != example["event"]
            )
            assert call(**args, rows=test) == r
            controls = dict(changed=example["event"], unaffected=159, restored=True)
        results[mode] = dict(
            selected=r["selected"],
            pin=r["pin"],
            invoked=len(impacts),
            gain=impacts.count(1),
            loss=impacts.count(-1),
            net=sum(impacts),
            disagree=sum(e["disagreement"] for e in ev),
            controls=controls,
        )
    byarm = defaultdict(int)
    byevent = defaultdict(list)
    for row in score:
        byarm[row["arm"]] += row["gain"]
        byevent[row["event"]].append(row["gain"])
    results["fixed_hindsight"] = byarm
    results["oracle_gain"] = sum(max(0, max(a)) for a in byevent.values())
    return results


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        print(json.dumps(study(Path(d)), indent=2))
