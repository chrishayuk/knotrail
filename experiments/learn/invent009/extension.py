"""Exploratory checks on new seeded episodes. Reuse the frozen public workers."""

import json
import sys
import tempfile
import shutil
import subprocess
from pathlib import Path
from cases import request, cases, evaluate, held

b = Path(sys.argv[1]).resolve()
worker = b / "transform"
base = Path(sys.argv[2]).resolve()
with tempfile.TemporaryDirectory() as d:
    w = Path(d)
    training = shutil.copyfile(base / "training", w / "copy")
    report = json.loads(subprocess.check_output([b / "remap", training]))

    def test(name, domain, mode, seed, policy, pin=None, budget=1):
        examples, goals = cases(seed, domain, 18, mode)
        db = w / name
        prior = dict(path=str(training), pin=pin) if pin else None
        fit = request(
            worker,
            db,
            op="fit",
            episodes=examples,
            policy=policy,
            prior=prior,
            limit=budget,
            seed=471,
        )
        pts = held(domain)
        scored = request(worker, db, op="read", pin=fit["pin"], inputs=pts)["rows"]
        success = []
        for row, goal in zip(scored, goals, strict=True):
            success.append(row["answers"] == [evaluate(domain, x, goal) for x in pts])
            if row["protected"] is not None:
                assert row["protected"] == [evaluate(domain, x, (0, 1, 2)) for x in pts]
        return fit, success

    pins = [report["before"], report["after"], report["before"]]
    outcomes = [
        test(f"fused-{i}", "sets", "compose", 34071, "fused", p, 5)
        for i, p in enumerate(pins)
    ]
    assert len({r["pin"] for r, s in outcomes}) == 1
    assert all(sum(s) == 18 for r, s in outcomes)
    assert all(r["episodes"] == outcomes[0][0]["episodes"] for r, s in outcomes)
    report["fused"] = {
        "pin": outcomes[0][0]["pin"],
        "complete": sum(outcomes[0][1]),
        "held": 18 * 64,
    }
    # Active retention. A receipt is the previous first-trial fit on the same
    # supplied cue. All three cues receive paid trials in each block.
    totals = {}
    train = []
    for part, domain in enumerate(["sets", "relations"]):
        rows = []
        labels = {}
        for mi, mode in enumerate(["match", "shift"]):
            for j in range(2):
                variant = mode if j == 0 else ("shift" if mode == "match" else "match")
                tag = f"{domain}-{mode}-{j}"
                trial, unused = test(
                    "trial-" + tag,
                    domain,
                    mode,
                    42000 + part * 100 + mi * 10 + j,
                    "apply",
                    pins[0],
                )
                r, win = test(
                    "new-" + tag,
                    domain,
                    variant,
                    52000 + part * 100 + mi * 10 + j,
                    "apply",
                    pins[0],
                )
                f, alt = test(
                    "fresh-" + tag,
                    domain,
                    variant,
                    52000 + part * 100 + mi * 10 + j,
                    "fast",
                )
                for i, (previous, x, y) in enumerate(
                    zip(trial["episodes"], win, alt, strict=True)
                ):
                    event = f"{tag}-{i}"
                    row = dict(
                        group=tag,
                        event=event,
                        arm="keep",
                        offer=event,
                        base=0.0,
                        permission="one",
                        pin=pins[0],
                        attrs=[int(previous["selected"] is not None)],
                    )
                    labels[event] = [x, y]
                    if part == 0 and j == 0:
                        record, other = r["episodes"][i], f["episodes"][i]
                        train.append(
                            dict(
                                row,
                                gain=int(record["selected"] is not None)
                                - int(other["selected"] is not None),
                            )
                        )
                    if part == 1:
                        rows.append(row)
        if part == 1:
            a = w / "authority"
            p = request(b / "authority", a, op="fit", mode="context", rows=train)
            q = request(b / "authority", a, op="predict", pin=p["pin"], rows=rows)
            assert q == request(
                b / "authority", a, op="predict", pin=p["pin"], rows=rows
            )
            for decision, row in zip(q["events"], rows, strict=True):
                assert (
                    not decision["group_overlap"] and row["event"] == decision["event"]
                )
                i = int(row["event"].split("-")[-2])
                t = totals.setdefault(
                    ["stable", "reversal"][i],
                    dict(n=0, active=0, fresh=0, learned=0, last=0, kept=0),
                )
                x, y = labels[row["event"]]
                retain = decision["choice"] is not None
                t["n"] += 1
                t["kept"] += retain
                t["active"] += x
                t["fresh"] += y
                t["learned"] += x if retain else y
                t["last"] += x if row["attrs"][0] else y
            report["retention"] = dict(
                scope="one attempt", fit=p["pin"], selected=p["selected"], totals=totals
            )
    print(json.dumps(report, indent=2, sort_keys=True))
