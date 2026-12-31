"""Artificial paired continuation controls with an invariant observable prefix."""

from evaluate import audit, report
from pathlib import Path
import tempfile
import json
import random
from collections import Counter


def trajectory(origin, profile, shift):
    # Equal beginning. A fixed policy repeatedly increments the state until
    # it reaches a profile-specific terminal trap. The score is cumulative.
    rng = random.Random(origin)
    bias = rng.choice([-1, 0, 1])
    limit = (2 if profile == 0 else 5) if not shift else (5 if profile == 0 else 2)
    scores = []
    for cap in [0, 1, 5]:
        location = 0
        reward = 0
        seen = []
        for tick in range(5):
            act = int(tick < cap)
            seen.append((location, act))
            location += act
            if act:
                reward += 1 + bias if location <= limit else -2 + bias
        scores.append((reward, seen))
    assert scores[1][1][0] == scores[2][1][0]
    return [r for r, _ in scores]


def population(seed, n, train, shift=False):
    data = []
    for group in range(n):
        origin = seed + group
        for j in range(4):
            # A sparse region has direct evidence from very few groups.
            profile = int((group + j) % 2)
            rare = int(group < 2 if train else group % 4 == 0)
            score = trajectory(origin, profile, shift)
            for slot, permission in enumerate(["once", "repeat"], start=1):
                row = dict(
                    group=str(origin),
                    event=f"{origin}/{j}",
                    offer=permission,
                    arm="correction",
                    permission=permission,
                    attrs=[profile, rare],
                    base=0,
                    pin="synthetic-r1",
                )
                row["gain"] = score[slot] - score[0]
                data.append(row)
    return data


def main(root):
    counts = Counter()
    for seed in range(12):
        train = population(seed * 200, 40, True)
        fresh = population(seed * 200 + 80, 64, False)
        shifted = population(seed * 200 + 80, 64, False, True)

        def predict(rows):
            return [{k: v for k, v in r.items() if k != "gain"} for r in rows]

        assert predict(fresh) == predict(shifted)
        grants = audit(root, str(seed), train, predict(fresh))
        for name, rows in [("stable", fresh), ("reversal", shifted)]:
            labels = {(r["event"], r["offer"]): r["gain"] for r in rows}
            record = report(grants, labels)
            for k in ("once", "repeat"):
                counts[name + "/" + k] += sum(
                    v for (event, kind), v in labels.items() if kind == k
                )
            counts[name + "/original"] += record["original"]["realized"]
            for k in ("stable", "guard"):
                for match in ("highest", "screen"):
                    for field in ("issued", "realized"):
                        counts[f"{name}/{k}/{match}/{field}"] += record[k][match][field]
                counts[f"{name}/{k}/random_mean"] += record[k]["random_mean"]
    return counts


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as td:
        print(json.dumps(main(Path(td)), sort_keys=True, indent=2))
