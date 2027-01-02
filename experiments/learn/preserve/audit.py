"""Frozen evaluation only. No resulting labels flow back to the fit."""

import os, sys, json
from pathlib import Path
from collections import Counter
from fractions import Fraction
from finite import BASE, UNIT, domain

d = Path(sys.argv[1]).resolve()
root = Path(__file__).resolve().parent


def load(name):
    return json.load(open(d / (name + ".json")))


bank = load("bank")
ps = list(map(tuple, load("policies")))
rows = [json.loads(s) for s in open(d / "features.jsonl")]
model = load("cold")
assert model["pin"] == load("fit")["pin"]
votes = iter(model["predictions"])
fw = load("forward")
assert fw["flags"] == load("flags")
os.chdir(root.parent / "invent-control")
sys.path.insert(0, str(Path.cwd()))
import oracle

assert BASE == oracle.base and set(ps) == set(oracle.pool())
baseline = oracle.run()
assert baseline["legal"] == 455
out = dict(
    compiled=bank["summary"],
    transitions=fw["transitions"],
    fit=load("fit"),
    chosen=model["cols"],
)
r = Counter()
proposals = []
for b in range(2):
    for onset in range(12, 37):
        f = oracle.law(onset, bool(b))
        ref = f(0, False, 0, BASE)
        for j, q in enumerate(ps):
            idx = (b * 25 + onset - 12) * len(ps) + j
            x = rows[idx]
            assert (x["edit"], x["bank"], x["onset"]) == (j, b, onset)
            v = f(0, False, 0, q)
            tie = v[1:] == ref[1:]
            assert x["attrs"][4] == int(fw["flags"][idx] & 15 == 0)
            if x["single"]:
                assert tie == x["label"]
                continue
            offered = next(votes)
            r["test"] += 1
            r["ties"] += tie
            r["proposed"] += offered
            r["wrong"] += offered and not tie
            r["missed"] += tie and not offered
            r["paired_damage_despite_tie"] += offered and bool(fw["flags"][idx] & 3)
            r["paired_identical"] += offered and x["attrs"][4]
            r["support_only_wrong"] += x["attrs"][3] and not tie
            if offered and not tie:
                proposals.append([q, b, onset])
        f.cache_clear()
assert next(votes, None) == None
out["held"] = r
out["false_examples"] = proposals[:2]
families = [oracle.family(ps + [BASE], 12, 25, c) for c in (False, True)] + [
    oracle.family(ps + [BASE], 44, 16)
]
valid = []
safe = Counter()
for j, q in enumerate(ps):
    trigger = families[2][j][2] > families[2][-1][2]
    u = sum(x[j][0] - x[-1][0] for x in families)
    repays = u * 100000000 > 554247426
    details = []
    for b in range(2):
        f = families[b]
        row = bank["banks"][b][j]
        assert tuple(row["q"]) == q
        v = [Fraction(n, 25 * UNIT) for n in row["counts"]]
        for k in [0, 1]:
            assert v[k + 2] - v[k] == f[j][1 + k] - f[-1][1 + k]
        details.append(v)
    pop = all(x[2] >= x[0] and x[3] >= x[1] for x in details)
    paired = all(not (x[0] or x[1]) for x in details)
    safe["paired"] += paired
    safe["population"] += pop
    safe["paired_and_trigger"] += paired and trigger
    safe["paired_and_useful"] += paired and trigger and repays
    safe["population_and_trigger"] += pop and trigger
    if pop and trigger and repays:
        valid.append(
            dict(
                q=q,
                delta=float(u),
                ordinary=list(map(float, details[0])),
                recurring=list(map(float, details[1])),
            )
        )
assert len(valid) == 6
assert {tuple(v["q"]) for v in valid} == {
    tuple(x["policy"])
    for x in json.load(open(root.parent / "preservation/report.json"))[
        "exact_preservation"
    ]
}
out["contracts"] = safe
out["beneficial"] = sorted(valid, key=lambda x: -x["delta"])
# Challenge clock exchangeability by disabling the new reading of the first single edit.
q = next(x["q"] for x in valid if sum(i != j for i, j in zip(x["q"], BASE)) == 1)
clock = next(b for a, b in zip(BASE, q) if a != b)


def intervention(blocked):
    counts = [0, 0]
    identical = 0
    for onset in range(12, 37):
        tree, project, _, joint, finish = domain(onset, False, blocked)
        a = tree(BASE)[0]
        b = tree(q)[0]
        identical += project(a, 1, True) == project(b, 1, True)
        for flags, mass, *rest in joint(a, b):
            for i in (0, 1):
                counts[i] += mass * (flags[i + 2] - flags[i])
        finish()
    return dict(renamed=identical, change=[x / (25 * UNIT) for x in counts])


out["condition"] = dict(
    q=q,
    clock=clock,
    original=intervention(None),
    withdraw=intervention(clock),
    sham=intervention(0),
)
assert out["condition"]["original"] == out["condition"]["sham"]
w = [json.loads(line) for line in open(d / "witness.jsonl")]
top = list(out["beneficial"][0]["q"])
case = min(
    (
        x
        for x in w
        if x["q"] == top and x["cyclic"] and x["before"] == 3 and x["after"] != 3
    ),
    key=lambda z: z["bits"].bit_count(),
)
out["counterexample"] = dict(case, ones=[i for i in range(64) if case["bits"] >> i & 1])
print(json.dumps(out, indent=2))
