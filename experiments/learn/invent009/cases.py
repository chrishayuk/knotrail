"""Independent synthetic reference data. The worker receives only observed input/output rows."""

from itertools import product
import json
from pathlib import Path
import random
import subprocess

BASE = (0, 1, 2)
TRANSPOSE = [(1, 0, 2), (2, 1, 0), (0, 2, 1)]
CYCLES = [(1, 2, 0), (2, 0, 1)]
DOMAINS = ["difference", "sets", "relations"]


def relation(a, b):
    def pairs(mask):
        return {
            (i, j) for i, j in product(range(2), repeat=2) if mask & (1 << (i * 2 + j))
        }

    return sum(
        1 << (i * 2 + j)
        for i, j in {(x, y) for x, m in pairs(a) for n, y in pairs(b) if m == n}
    )


def evaluate(domain, point, permutation):
    x, y, z = (point[i] for i in permutation)
    if domain == "difference":
        return 4 * x - 2 * y - z
    if domain == "sets":

        def moved(a, b):
            return sum(
                1 << i
                for i in range(8)
                if b & (1 << i) and a & ((1 << i) | (1 << i) >> 1)
            )

        return moved(moved(x, y), z)
    assert domain == "relations"
    return relation(relation(x, y), z)


def cases(seed, domain, n, mode):
    rng = random.Random(seed)
    episodes = []
    refs = []
    for i in range(n):
        cue = i % 3
        dst = TRANSPOSE[cue]
        if mode == "shift":
            dst = TRANSPOSE[(cue + 1) % 3]
        if mode == "compose":
            dst = CYCLES[i % 2]
        if mode == "mix" and i % 5 == 4:
            dst = CYCLES[(i // 5) % 2]
        if mode == "teach" and i == n - 1:
            dst = CYCLES[0]
        bound = dict(difference=23, sets=96, relations=8)[domain]
        inputs = [tuple(rng.randrange(bound) for _ in range(3)) for j in range(49)]
        labels = [evaluate(domain, x, dst) for x in inputs]
        salt = rng.randrange(100)
        episodes.append(
            dict(
                vocabulary=domain,
                shared=i % 2 == 0,
                cue=cue,
                salt=salt % 20 if mode == "teach" else 20 + salt % 80,
                inputs=inputs,
                labels=labels,
            )
        )
        refs.append(dst)
    return episodes, refs


def held(domain):
    bounds = {
        "difference": range(37, 52),
        "sets": range(101, 256),
        "relations": range(8, 16),
    }[domain]
    rng = random.Random(71481)
    return [tuple(rng.choice(bounds) for _ in range(3)) for _ in range(64)]


def request(worker, db, **kw):
    out = json.loads(
        subprocess.check_output([worker, db], input=json.dumps(kw).encode())
    )
    assert out["ok"], out
    return out


def export(work, dev):
    with (
        (work / "offers.jsonl").open("w") as offers,
        (work / "outcomes.jsonl").open("w") as results,
    ):
        for domain, panel in dev.items():
            for i, row in enumerate(panel["episodes"]):
                event = f"{domain}-{i:03d}"
                for option in row["diagnostics"]:
                    id = f"{event}-{option['arm']}"
                    offers.write(
                        json.dumps(
                            dict(
                                group=event,
                                event=event,
                                offer=id,
                                arm=f"a{option['arm']}",
                                features=row["features"],
                            )
                        )
                        + "\n"
                    )
                    results.write(
                        json.dumps(dict(event=event, offer=id, **option)) + "\n"
                    )


def development(worker, work):
    panels = {}
    for i, domain in enumerate(DOMAINS):
        episodes, _ = cases(710 + i, domain, 60, "mix")
        panels[domain] = request(
            worker,
            work / f"development-{domain}",
            op="fit",
            episodes=episodes,
            policy="fresh",
            limit=5,
            seed=1,
        )
    export(work, panels)


if __name__ == "__main__":
    import sys

    development(sys.argv[1], Path(sys.argv[2]))
