"""Exploratory independent challenges and repeated discovery at matched cost."""

from discovery import features
from investigate import compile_index, mask, indexed, ask, run
from collections import Counter, defaultdict
from itertools import combinations
import random
import json


def challenge():
    x, rows, laws = features()
    # Broader challenger uses every Boolean function of any triple.
    expanded = set()
    for a, b, c in combinations(range(6), 3):
        for law in range(256):
            expanded.add(tuple(law >> (4 * t[a] + 2 * t[b] + t[c]) & 1 for t in x))
    broad = compile_index(dict(rows=sorted(expanded)))
    totals = defaultdict(Counter)

    def verify(kind, i, table, truth):
        p = dict(rows=table, costs=[1] * 64, budget=64, observations=[])
        first = run(p, truth, "worker", compile_index(p))
        stats = totals[kind]
        stats["n"] += 1
        if not first["survivors"]:
            stats["direct_conflict"] += 1
            return
        assert first["survivors"] == 1
        seen = first["path"]
        p["observations"] = [[j, truth[j]] for j in seen]
        [winner] = ask(p)["survivors"]
        if table[winner] == truth:
            stats["valid"] += 1
            return
        stats["false_agreement"] += 1
        for policy in ["broad", "fallback", "random", "fixed", "far"]:
            available = [q for q in range(64) if q not in seen]
            ids = mask(dict(p, rows=expanded), broad)
            if kind != "exception":
                assert ids
            rng = random.Random(130 + i)
            tests = []
            while available:
                if policy in ("broad", "fallback"):
                    # Count surviving challengers that would refute the incumbent.
                    q = max(
                        available,
                        key=lambda q: (
                            ids & broad[q][1 - table[winner][q]]
                        ).bit_count(),
                    )
                    if not (ids & broad[q][1 - table[winner][q]]):
                        if policy == "broad":
                            break
                        q = rng.choice(available)
                elif policy == "random":
                    q = rng.choice(available)
                elif policy == "far":
                    q = max(
                        available,
                        key=lambda q: min((q ^ s).bit_count() for s in seen + tests),
                    )
                else:
                    q = available[0]
                available.remove(q)
                tests.append(q)
                stats[policy + "_queries"] += 1
                if truth[q] != table[winner][q]:
                    for b in (1, 3, 8, 64):
                        stats[f"{policy}_{b}"] += int(len(tests) <= b)
                    break
                ids &= broad[q][truth[q]]

    for i, truth in enumerate(rows):
        verify("omitted", i, rows[:i] + rows[i + 1 :], truth)
        # An adversarial change on a single unseen coordinate. No warning in the prefix.
        qset = run(
            dict(rows=rows, costs=[1] * 64, observations=[], budget=64),
            truth,
            "split",
            compile_index({"rows": rows}),
        )["path"]
        defective = truth.copy()
        defective[
            random.Random(4000 + i).choice([q for q in range(64) if q not in qset])
        ] ^= 1
        verify("exception", i, rows, defective)
    for i, (a, b, c) in enumerate(combinations(range(6), 3)):
        verify("triple", i, rows, [r[a] ^ r[b] ^ r[c] for r in x])
    for k, s in totals.items():
        assert s["fallback_64"] == s["false_agreement"] == s["random_64"]
        if k != "exception":
            assert s["broad_64"] == s["false_agreement"]
    return dict(challenger=len(expanded), counts=totals)


def inheritance():
    x, rows, laws = features()
    idx = compile_index({"rows": rows})
    # Last identified relation can bias the next investigation, never exclude alternatives.
    # Every query must partition the full survivor set. All arms see the same world order.
    out = defaultdict(Counter)
    for env in ("stable", "switch", "independent"):
        for seed in range(12):
            rng = random.Random(2300 + seed)
            seq = []
            pair = (0, 1)
            for step in range(24):
                if (
                    step == 0
                    or env == "independent"
                    or (env == "switch" and not step % 4)
                ):
                    pair = rng.choice(list(combinations(range(6), 2)))
                a, b = pair
                law = rng.choice([1, 2, 4, 6, 7, 8, 9, 11, 13, 14])
                seq.append(rows[laws.index((a, b, law))])
            for policy in (
                "fresh",
                "inherited",
                "shuffled",
                "unrelated",
                "random",
                "exhaustive",
                "fresh_full",
                "inherited_full",
                "tiebreak",
            ):
                history = []
                for step, truth in enumerate(seq):
                    budget = (
                        64 if policy == "exhaustive" or policy.endswith("_full") else 8
                    )
                    ids = (1 << len(rows)) - 1
                    prior = None
                    if history and policy in (
                        "inherited",
                        "inherited_full",
                        "tiebreak",
                        "shuffled",
                        "unrelated",
                    ):
                        a, b, _ = laws[history[-1]]
                        if policy == "shuffled":
                            a, b, _ = laws[
                                random.Random(3100 + step + seed).choice(history)
                            ]
                        if policy == "unrelated":
                            a, b = sorted(set(range(6)) - {a, b})[:2]
                        prior = sum(
                            1 << h
                            for h, (u, v, _) in enumerate(laws)
                            if (u, v) == (a, b)
                        )
                    cost = 0
                    order = list(range(64))
                    if policy == "random":
                        random.Random(seed * 1000 + step).shuffle(order)
                    while cost < budget and (
                        ids.bit_count() > 1 or policy == "exhaustive"
                    ):
                        if policy in ("random", "exhaustive"):
                            q = order[cost]
                        elif policy == "tiebreak" and prior is not None:
                            # Unit-cost binary probes. Exploit experience only within
                            # ties for maximum separation across all live rows.
                            def key(q):
                                def pairs(group):
                                    zeros = (group & idx[q][0]).bit_count()
                                    return zeros * (group.bit_count() - zeros)

                                return pairs(ids), pairs(ids & prior)

                            q = max(range(64), key=key)
                        else:
                            q = (
                                None
                                if prior is None
                                else indexed(ids & prior, idx, [1] * 64, budget - cost)
                            )
                            if q is None:
                                q = indexed(ids, idx, [1] * 64, budget - cost)
                        ids &= idx[q][truth[q]]
                        cost += 1
                    if ids.bit_count() == 1:
                        history.append(ids.bit_length() - 1)
                    out[env + "/" + policy].update(
                        success=int(ids.bit_count() == 1), n=1, cost=cost
                    )
    return out


if __name__ == "__main__":
    print(json.dumps(dict(challenge=challenge(), lifetime=inheritance()), indent=2))
