"""Reference, dependency, conditional value and continuation controls."""

from investigate import ask, advance, cold
from itertools import product, permutations
from collections import Counter, defaultdict
from pathlib import Path
import math
import random
import json
import tempfile


def references():
    # Two opposite cue mappings. Ask for a value to identify the slot then
    # select from occurrence IDs alone on disjoint payloads.
    panel = dict(
        rows=[[7, 7, 2, 9], [7, 7, 9, 2]],
        costs=[1, 1, 1, 0],
        observations=[[0, 7]],
        budget=1,
    )
    assert ask(panel)["next"] == 2
    tests = Counter()
    for target in (0, 1):
        lesson = advance(panel, 2, panel["rows"][target][2])
        [slot] = ask(lesson)["survivors"]
        assert slot == target
        for seed in range(32):
            ids = random.Random(seed + 400).sample(range(1000, 999999), 3)
            for ordered in permutations(ids):
                ref = ordered[slot]
                assert ref == ordered[target]
                data = dict.fromkeys(ids, 41)
                tests["equal"] += 1
                for src in ids:
                    after = {**data, src: 87}
                    assert (after[ref] == 87) == (src == ordered[target])
                    tests["interventions"] += 1
                # Each outer or inner switch must have its own effect.
                inner = ordered[slot]
                producer = ("result", inner)
                other = ("literal", ordered[2])
                for outer in (0, 1):
                    root = [producer, other][outer]
                    flipped = [("result", ordered[1 - slot]), other][outer]
                    assert (root != flipped) == (outer == 0)
                    assert root != [producer, other][1 - outer]
                    tests["inner" if outer == 0 else "bypass"] += 1
                    tests["outer"] += 1
    return tests


def composition(tmp):
    # Explicit Core calls with disjoint held-out operands. Bind by scalar labels.
    db = tmp / "compose"

    def call(op, **args):
        return cold(db, op, exe="learn-context", **args)

    obs = [[{}, [2, c, 7], y] for c, y in zip("abc", [9, 14, -5])]
    for t in ("x", "y"):
        obs.extend(
            [
                [{"k": t}, [2, "a", 3, "b", 4], 14 if t == "x" else 20],
                [{"k": t}, [2, "b", 3, "a", 4], 10 if t == "x" else 14],
            ]
        )
    fit = call("fit", observations=obs)
    queries = []
    expected = []
    for a in range(9, 25):
        b, c = a + 2, a + 4
        for label, program, value in [
            ("base", [a, "a", b, "b", c], a + b * c),
            ("inner", [a, "a", b, "b", c + 1], a + b * (c + 1)),
            ("outer", [a + 1, "a", b, "b", c], a + 1 + b * c),
            ("switch", [a, "a", b, "b", c], (a + b) * c),
        ]:
            queries.append([{"k": "y" if label == "switch" else "x"}, program])
            expected.append(value)
    rows = call("predict", pin=fit["pin"], queries=queries)["rows"]
    assert [r["value"] for r in rows] == expected
    for i, r in enumerate(rows):
        calls = {x["id"]: x for x in r["execution"]["calls"]}
        child = calls[6 - r["root"]]
        use = next(x for x in calls[r["root"]]["inputs"] if x["source"] == child["id"])
        assert (
            use["result"] == child["result"]
            and use["provenance"] == child["provenance"]
        )
        if i % 4 == 0:
            assert len(set(expected[i : i + 4])) == 4
            off = call("withhold", pin=fit["pin"], query=queries[i], use=use["use"])
            assert off["rows"][0]["status"] == "missing"
    assert rows == call("predict", pin=fit["pin"], queries=queries)["rows"]
    return dict(rows=len(rows), blocks=16, restored=True, pin=fit["pin"])


def bridges(tmp):
    report = {}
    for a, b in product([True, False], repeat=2):
        db = tmp / f"bridge-{a}-{b}"
        train = [[{}, [2, c, 7], y] for c, y in zip("abc", [9, 14, -5])]
        questions = []
        for ctx in ("p", "q"):
            k = {"case": ctx}
            if a:
                train.append([k, [3, "c", 4, "a", 5], 4 if ctx == "p" else -6])
            if b:
                train.append([k, [3, "c", 4, "b", 5], -17 if ctx == "p" else -5])
            train.append([k, [2, "c", 5, "c", 3], -6])
            questions.extend(
                [[k, [37, x, 41, y, 43]] for x, y in [("a", "b"), ("b", "a")]]
            )
        fit = cold(db, "fit", exe="learn-context", observations=train)
        out = cold(
            db, "predict", exe="learn-context", pin=fit["pin"], queries=questions
        )["rows"]
        answers = [r["value"] for r in out]
        assert answers == ([1800, 1560, 3354, 3108] if a and b else [None] * 4)
        report[str((a, b))] = answers
    return report


def vocabulary():
    # Opaque event sequences. No human word boundaries or hand-selected spans.
    # Fit conditional count models on growing histories. Freeze before scoring.
    def make(seed):
        rng = random.Random(seed)
        for _ in range(1800):
            digits = tuple(rng.randrange(4) for _ in range(4))
            yield (
                digits,
                (digits[-2] ^ digits[-1]) if rng.random() < 0.9 else rng.randrange(4),
            )

    train, check, test = [list(make(i)) for i in range(3)]
    counts = defaultdict(Counter)
    for x, y in train:
        for k in range(1, 4):
            counts[x[-k:]][y] += 1

    def prob(span, y):
        return (counts[span][y] + 1) / (sum(counts[span].values()) + 4)

    def incumbent(x, y, kind):
        return 0.91 if kind and y == x[-2] ^ x[-1] else 0.03 if kind else 0.25

    def gains(data, kind):
        g = Counter()
        for x, y in data:
            for k in range(1, 4):
                span = x[-k:]
                base = incumbent(x, y, kind)
                g[span] += math.log2((base + prob(span, y)) / (2 * base))
        return g

    def score(selected, kind):
        total = 0
        for x, y in test:
            candidates = [x[-k:] for k in range(1, 4) if x[-k:] in selected]
            if candidates:
                base = incumbent(x, y, kind)
                total += math.log2((base + prob(candidates[-1], y)) / (2 * base))
        return round(total, 5)

    accepted = [{s for s, v in gains(check, i).items() if v > 1} for i in (0, 1)]
    old, new = accepted
    frequent = set(sorted(counts, key=lambda s: -sum(counts[s].values()))[: len(old)])

    def random_scores(kind):
        return [
            score(set(random.Random(s).sample(list(counts), len(old))), kind)
            for s in range(64)
        ]

    # For this small family the best always-on single length can also be checked.
    return dict(
        candidates=len(counts),
        by_length=[Counter(map(len, s)) for s in accepted],
        dropped=len(old - new),
        admitted=len(new - old),
        gains=[
            dict(
                stale=score(old, i),
                requalified=score(new, i),
                withdrawn=score(set(), i),
                frequent=score(frequent, i),
                fixed=[score([s for s in counts if len(s) == k], i) for k in (1, 2, 3)],
                random_mean=round(sum(random_scores(i)) / 64, 5),
            )
            for i in (0, 1)
        ],
    )


def continuation():
    # Paired finite transition tables. Qualify every commitment by full suffix.
    # There is a supplied terminal objective, never a value inferred from training.
    counts = Counter()
    for seed in range(256):
        rng = random.Random(8450 + seed)
        edges = [rng.sample(range(12), 2) for _ in range(12)]
        payoff = rng.sample(range(12), 12)

        def rollout(schedule, forced=None):
            states = [0]
            for step, action in enumerate(schedule):
                src = states[-1] if forced is None else forced[step]
                states.append(edges[src][action])
            return states, payoff[states[-1]]

        base, v = rollout([0] * 5)
        once, a = rollout([1, 0, 0, 0, 0])
        repeated, b = rollout([1] * 5)
        assert once[1] == repeated[1]
        forced, f = rollout([1] * 5, base)
        random_path, r = rollout([1] + [rng.randrange(2) for _ in range(4)])
        opt = max(rollout(seq)[1] for seq in product(range(2), repeat=5))
        protected = max(a, b, v)
        counts["once_wins" if a > b else "repeated_wins" if b > a else "ties"] += 1
        counts["forced_disagrees"] += int(f != b)
        counts["strict_improvements"] += int(protected > v)
        counts["immediate_override_losses"] += int(
            payoff[once[1]] > payoff[base[1]] and b < v
        )
        counts.update(
            dict(
                incumbent=v,
                once=a,
                repeated=b,
                random=r,
                best_frozen=protected,
                optimal=opt,
            )
        )
    return counts


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        print(
            json.dumps(
                dict(
                    references=references(),
                    composition=composition(Path(d)),
                    bridges=bridges(Path(d)),
                    vocabulary=vocabulary(),
                    continuation=continuation(),
                ),
                indent=2,
            )
        )
