"""Execute each acquisition and assessment in a new Rust process."""

from pathlib import Path
import json
import subprocess
import sys
from worlds import world

worker, where = sys.argv[1:]
timings = {}
work = Path(where).resolve()


def call(db, **request):
    response = json.loads(
        subprocess.check_output([worker, db], input=json.dumps(request).encode())
    )
    assert response["ok"], response
    return response


def run(name, panel, policy, prior=None):
    db = work / f"{name}-{policy}"
    cases, hidden = zip(*panel)
    data = call(db, op="fit", cases=cases, policy=policy, prior=prior, seed=717171)
    timer = data.pop("us")
    timings[str(db.name)] = timer

    def read(pin):
        return call(db, op="read", pin=pin, points=[h["held"] for h in hidden])

    old = read(data["before"])
    new = read(data["pin"])
    assert new == read(data["pin"])
    assert old == read(data["before"])
    correct = passed = accepted = isolated = matched = shared = 0
    for h, base, row, r in zip(
        hidden, old["rows"], new["rows"], data["records"], strict=True
    ):
        assert base["active"] == base["protected"] == row["protected"] == h["before"]
        assert base["sites"] == base["sibling_sites"] == row["sibling_sites"]
        edits = sum(a != b for a, b in zip(base["sites"], row["sites"], strict=True))
        if r["accepted"]:
            uses = r["transaction"]["uses"]
            # The worker did not receive this oracle. Check the ordered
            # occurrence mapping as well as the aggregate answer.
            assert sorted(r["actions"]) == h["wiring"]
            for use in uses:
                i = base["sites"].index(use["old"])
                assert row["sites"][i] == use["new"]
                assert [use["from"][j] for j in dict(h["wiring"])[i]] == use["to"]
            assert edits == len(uses)
            shared += len({a for x in uses for a in x["from"]}) < 2 * len(uses)
        else:
            assert edits == 0
        isolated += len(row["protected"])
        accepted += r["accepted"]
        matched += r["prior_pass"]
        good = sum(a == b for a, b in zip(row["active"], h["expected"], strict=True))
        correct += good
        passed += good == len(h["held"])
        r["held_correct"] = good
    Path(str(db) + ".json").write_text(json.dumps(data, indent=2))
    c = data["cost"]
    summary = dict(
        pin=data["pin"],
        before=data["before"],
        events=len(panel),
        complete=passed,
        correct=correct,
        protected=isolated,
        accepted=accepted,
        prior_pass=matched,
        shared=shared,
        cost=c,
        search=c["site_calls"] + c["projection_calls"],
        segments=data["segments"],
        cold=new["cost"],
        nodes=[
            min(r["nodes"] for r in data["records"]),
            max(r["nodes"] for r in data["records"]),
        ],
    )
    print(
        name,
        policy,
        passed,
        len(panel),
        summary["search"],
        c["index_entries"],
        timer,
        file=sys.stderr,
    )
    return summary, data


source = [
    world(101 + i, "arithmetic", ["a", "b"][i % 2], 10 + i % 6, True) for i in range(20)
]
summary = {}
training, source_receipt = run("source", source, "teach")
summary["source"] = training
cheap, _ = run("source", source, "compact")
assert cheap["pin"] == source_receipt["corrected"]
summary["cheap"] = cheap
plain, _ = run("source", source, "fresh")
assert plain["pin"] == source_receipt["corrected"]
assert plain["cost"] == training["cost"]
summary["plain"] = plain
summary["induction"] = source_receipt["induction"]
prior = dict(path=str(work / "source-teach"), pin=training["pin"])
library = call(prior["path"], op="inspect", pin=prior["pin"])
summary["library"] = library
for i, (name, domain, mode, n) in enumerate(
    [
        ("new", "arithmetic", "both", 24),
        ("relation", "relation", "both", 28),
        ("duel", "duel", "both", 36),
        ("double", "arithmetic", "wide", 48),
        ("large", "arithmetic", "wide", 96),
        ("shift", "arithmetic", "shift", 24),
        ("missing", "relation", "missing", 28),
    ]
):
    panel = [
        world(1000 + 100 * (0 if mode == "shift" else i) + k, domain, mode, n + k)
        for k in range(8)
    ]
    if name == "new":
        same_graphs = panel
    if name == "shift":
        for (q, h), (x, y) in zip(same_graphs, panel, strict=True):
            assert all(q[k] == x[k] for k in ("domain", "groups", "salt", "points"))
            assert h["held"] == y["held"] and q["answers"] != x["answers"]
    summary[name] = {}
    arms = ["execute", "order", "fresh", "compact"]
    if mode == "both":
        arms += ["global", "atomic", "random"]
    if mode in ("shift", "missing"):
        arms += ["repair"]
    for arm in arms:
        summary[name][arm], details = run(
            name, panel, arm, None if arm in ("fresh", "compact") else prior
        )
        if arm in ("execute", "order") and mode in ("shift", "missing"):
            why = "contradicted" if mode == "shift" else "no_match"
            assert all(
                not rec["accepted"] and rec["reason"] == why
                for rec in details["records"]
            )
    assert len({r["before"] for r in summary[name].values()}) == 1
    assert summary[name]["execute"]["pin"] == summary[name]["order"]["pin"]
# Keep graph structure and input data fixed but reallocate all occurrence IDs.
newids = [(dict(c, salt=9000 + i), h) for i, (c, h) in enumerate(same_graphs)]
summary["relabel"], relabeled = run("relabel", newids, "execute", prior)
native = json.loads((work / "new-execute.json").read_text())
assert summary["relabel"]["complete"] == 8
assert native["before"] != summary["relabel"]["before"]
for a, b in zip(native["records"], relabeled["records"], strict=True):
    assert a["actions"] == b["actions"]
    assert a["root"] != b["root"]
assert library == call(prior["path"], op="inspect", pin=prior["pin"])
assert training["complete"] == 20
assert [
    (r["mask"], r["value"], r["action"], r["support"])
    for r in summary["induction"]["rules"]
] == [(5, 5, [1, 0], 10), (10, 10, [1, 1], 10)]
# All approaches are charged the full 20 initial discoveries. A fresh
# baseline has no induction cost or induction segment.
for arm in ("execute", "order", "fresh", "compact"):
    totals = {}
    selected = [
        summary[name][arm] for name in ("new", "relation", "duel", "double", "large")
    ]
    start = cheap if arm == "compact" else training
    for r in [start] + selected:
        for key, value in r["cost"].items():
            totals[key] = totals.get(key, 0) + value
    totals["induction_checks"] = (
        summary["induction"]["checks"] if arm in ("execute", "order") else 0
    )
    totals["segment_bytes"] = sum(start["segments"][:2]) + sum(
        sum(s["segments"]) for s in selected
    )
    if totals["induction_checks"]:
        totals["segment_bytes"] += training["segments"][2]
    totals["search"] = totals["site_calls"] + totals["projection_calls"]
    totals["held"] = sum(s["correct"] for s in selected)
    totals["complete"] = sum(s["complete"] for s in selected)
    totals["transfer_only"] = totals["search"] - start["search"]
    summary.setdefault("lifetime", {})[arm] = totals
assert summary["lifetime"]["execute"]["complete"] == 40
(work / "timings.json").write_text(json.dumps(timings))
print(json.dumps(summary, sort_keys=True, indent=2))
