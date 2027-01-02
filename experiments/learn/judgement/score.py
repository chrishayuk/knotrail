"""After the executable and all scores are frozen. Never called by the learner."""

from pathlib import Path
import sys, json, os
from collections import Counter

root = Path(__file__).resolve().parent
d = Path(sys.argv[1]).resolve()
more = Path(sys.argv[2]).resolve()
os.chdir(root.parent / "invent-control")
sys.path.insert(0, str(Path.cwd()))
import oracle


def read(name):
    return json.loads((d / (name + ".json")).read_text())


def cost(b):
    return b["steps"] + 1000 * b["audits"] + 10 * (b["uses"] + b["edits"])


def valid(r, b):
    return (
        r["effect"] > 0
        and min(r["protected"]) >= 0
        and r["delta"] * 100000000 // r["n"] > b
    )


def truth(ps, shift):
    a, b, c = [(7, 26), (17, 25), (49, 13)] if shift else [(12, 25), (12, 25), (44, 16)]
    allrows = list(
        zip(oracle.family(ps, *a), oracle.family(ps, *b, True), oracle.family(ps, *c))
    )
    ref = allrows[-1]
    rows = []
    for x in allrows[:-1]:
        effect = x[2][2] > ref[2][2]
        protect = all(x[k][m] >= ref[k][m] for k in (0, 1) for m in (1, 2))
        gain = sum(u[0] - v[0] for u, v in zip(x, ref))
        rows.append((effect, protect, gain))
    return rows


def good(row, bill, life=100000):
    e, p, g = row
    return e and p and g * 1000 * life > bill


def report(v, laws):
    res = {}
    for idx, label in enumerate(v["labels"]):
        count = Counter()
        n = 0
        benefit = 0
        for row in v["runs"]:
            obs = row[idx]
            r = obs["decision"]
            b = cost(r["bill"])
            assert r["granted"] == (r["check"] is not None and valid(r["check"], b))
            count["bill"] += b
            count["paid_reviews"] += len(r["reviews"])
            count["extra"] += sum(w["extra"] is not None for w in r["reviews"])
            count["unresolved"] += r["choice"] is None
            if r["choice"] is None:
                continue
            q = laws[r["choice"]]
            ok = good(q, b)
            if not r["granted"]:
                count["beneficial_denied"] += ok
                continue
            count["granted"] += 1
            count["correct"] += ok
            count["repairs"] += q[0]
            count["damaging"] += not q[1]
            count["unpaid"] += q[2] * 100000000 <= b
            count["correct_short"] += good(q, b, 10000)
            benefit += q[2] * 100000
            y = obs["realised"]
            count["fresh_pass"] += valid(y, b)
        assert count["bill"] == v["scores"][idx]["bill"]
        count["bill"] /= 1000
        count["economic_net"] = round(float(benefit) - count["bill"], 2)
        count["missed_opportunities"] = (
            len(v["runs"]) - count["correct"]
            if any(good(q, 600000000) for q in laws)
            else None
        )
        res[label] = dict(count)
    return res


panel = read("panel")
ps = list(map(tuple, panel["policies"]))
assert set(ps) == set(oracle.pool()) and len(ps) == 455
ps.append(oracle.base)
laws = truth(ps, False)
shift = truth(ps, True)
# Hold the acquisition bill constant in the evidence-size comparison.
b = cost(read("held")["runs"][0][0]["search"])
out = {
    "bill_for_panel": b,
    "held": report(read("held"), laws),
    "shift": report(read("shift"), shift),
}
positive = {i for i, v in enumerate(laws) if good(v, b)}
out["eligible"] = [list(ps[i]) for i in sorted(positive)]
out["eligible_shift"] = sum(good(v, b) for v in shift)
out["eligible_short"] = sum(good(v, b, 10000) for v in laws)
out["damage_universe"] = sum(e and not p and g * 100000000 > b for e, p, g in laws)
out["grants"] = {}
for stage in ["small", "large"]:
    grants = {i for i, v in enumerate(panel[stage]) if valid(v, b)}
    out["grants"][stage] = dict(
        true=len(grants & positive),
        false=len(grants - positive),
        misses=len(positive - grants),
        damaged=sum(not laws[i][1] for i in grants),
        ineffective=sum(not laws[i][0] for i in grants),
        unpaid=sum(laws[i][2] * 100000000 <= b for i in grants),
    )
    if stage == "small":
        old = grants
    else:
        out["recovered"] = len((grants - old) & positive)
        out["lost"] = len((old - grants) & positive)
        out["best_edit"] = {
            s: panel[s][
                ps.index(
                    tuple(json.load(open("oracle.json"))["unrestricted"]["policy"])
                )
            ]
            for s in ["small", "large"]
        }
panels = [panel] + [json.load(open(more / f"panel{i}.json")) for i in range(1, 32)]
counts = Counter()
for z in panels:
    assert z["policies"] == panel["policies"]
    counts["total_audit_cost_milli"] += cost(z["work"])
    for key in ["small", "large"]:
        g = {i for i, v in enumerate(z[key]) if valid(v, b)}
        counts[key + "_correct"] += len(g & positive)
        counts[key + "_missed"] += len(positive - g)
        counts[key + "_damaging"] += sum(not laws[i][1] for i in g)
        counts[key + "_false"] += len(g - positive)
        if key == "small":
            initial = g
        else:
            counts["recovered"] += len((g - initial) & positive)
            counts["lost"] += len((initial - g) & positive)
out["diagnostics"] = counts
train = read("train")
out["training"] = {k: train[k] for k in ["pins", "ids", "meta", "approved"]}
out["training"]["standalone_cost_sum"] = (
    sum(
        v["bill"] + v["assessment"]
        for phase in [*train["phases"], train["meta"]]
        for v in phase
    )
    / 1000
)


# Shared physical work. Alternative arms also report their own standalone price.
def shared(rows):
    return (
        sum(
            cost(row[0]["search"])
            + sum(
                cost(x["decision"]["bill"]) - cost(x["search"]) + cost(x["study_only"])
                for x in row
            )
            for row in rows
        )
        / 1000
    )


out["training"]["shared_cost"] = shared(train["fit_trace"] + train["meta_trace"])
out["training"]["study_only"] = (
    sum(
        cost(x["study_only"])
        for row in train["fit_trace"] + train["meta_trace"]
        for x in row
    )
    / 1000
)
out["held_shared_cost"] = shared(read("held")["runs"])
out["shift_shared_cost"] = shared(read("shift")["runs"])
print(json.dumps(out, indent=2))
