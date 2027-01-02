"""Audit saved outputs including group losses and independent forward integration."""

import json
from collections import defaultdict


def load(s):
    with open(s + ".json") as f:
        return json.load(f)


def forward(policy, onset, cycle):
    # Forward probability flow over the complete decision state, one step at a time.
    states = {(0, False, 0): 1.0}
    reward = 0.0
    for t in range(64):
        p = 0.965 if t >= onset and (not cycle or (t - onset) % 16 < 8) else 0.0
        nxt = defaultdict(float)
        for (index, active, bits), mass in states.items():
            if index < 7 and t == policy[index]:
                reward -= mass
                for ok, w in [(False, 1 - p), (True, p)]:
                    if w:
                        nxt[2 * index + 1 + ok, ok, bits] += w * mass
            elif active:
                reward += mass * (12 * p - 8)
                if p:
                    nxt[index, True, bits | 1 << (t % 2)] += p * mass
                nxt[index, False, bits] += (1 - p) * mass
            else:
                nxt[index, False, bits] += mass
        states = nxt
    assert abs(sum(states.values()) - 1) < 1e-10
    return (
        reward,
        sum(v for (_, _, b), v in states.items() if b),
        sum(v for (_, _, b), v in states.items() if b == 3),
    )


o = load("oracle")
for name in ("original", "unrestricted", "selected", "best_single"):
    v = o[name]
    for (start, n, cyclic), expect in zip(
        [(12, 25, False), (12, 25, True), (44, 16, False)], v["by_bank"]
    ):
        vals = list(
            zip(*(forward(v["policy"], k, cyclic) for k in range(start, start + n)))
        )
        assert all(abs(sum(z) / n - x) < 1e-9 for z, x in zip(vals, expect))
assert o["both"]["best"] == o["unrestricted"]
a = load("fit")["arrival"]["auto"]
assert not a["qualification"]["granted"]
assert a["search"]["work"]["trials"] == 456
for group in (load("test"), load("redirect")):
    for row in group["panels"].values():
        assert row["deployed"] == row["original"]
        for key, result in row.items():
            if key == "applicable":
                continue
            m = result["total"]
            assert m["net"] == 4 * m["lessons"] - 8 * m["failures"] - m["audits"]
            assert m["verified"] == 2 * m["acquired"]
            for metric, field in [
                ("children", "acquired"),
                ("recoveries", "recovered"),
                ("net", "net"),
            ]:
                assert (
                    result[metric][3] - result[metric][4]
                    == m[field] - row["original"]["total"][field]
                )
r = load("repeat")
assert len(r) == 32 and sum("choice" in v for v in r) == 24
grants = [v for v in r if v.get("granted")]
assert len(grants) == 12 and sum(v["choice_preserves"] for v in grants) == 3
assert (
    sum(v["checks"]["late"]["children"][0] for v in grants if v["choice_preserves"])
    == 777
)
for n in (10000, 100000):
    cells = [v for v in load("scale") if v["stories"] == n]
    assert len(cells) == 6 and len({v["cold"]["state"] for v in cells}) == 1
print(
    "Forward probabilities, paired scores, decisions, costs and native states verified"
)
