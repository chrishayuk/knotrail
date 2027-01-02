"""Scorer only, after freezing. Exact integration over the declared synthetic law."""

import json, itertools
from functools import cache
from fractions import Fraction
from pathlib import Path
import sys

base = tuple(json.load(open("original.json"))["policy"])


def pool():
    for k in (1, 2):
        for places in itertools.combinations(range(7), k):
            for values in itertools.product(range(0, 64, 4), repeat=k):
                if any(base[i] == v for i, v in zip(places, values)):
                    continue
                q = list(base)
                for i, v in zip(places, values):
                    q[i] = v
                if all(q[i] > q[(i - 1) // 2] for i in range(1, 7)):
                    yield tuple(q)


def law(onset, periodic):
    # From a paid observation the next audit is fixed, even if active use fails.
    # The only child state that matters is which input parities have been learnt.
    @cache
    def interval(start, end, active, mask):
        states = {(active, mask): 1}
        net = 0
        for t in range(start, end):
            p = 193 if t >= onset and (not periodic or (t - onset) % 16 < 8) else 0
            after = {}
            net *= 200
            for (on, m), count in states.items():
                if on and p:
                    key = True, m | (1 << (t % 2))
                    after[key] = after.get(key, 0) + p * count
                if on:
                    net += count * (4 * p - 8 * (200 - p))
                key = False, m
                after[key] = after.get(key, 0) + (200 - on * p) * count
            states = after
        return net, states

    @cache
    def sub(start, active, mask, tree):
        end = tree[0] if tree else 64
        reward, states = interval(start, end, active, mask)
        if not tree:
            return (
                reward,
                sum(c for (_, m), c in states.items() if m),
                sum(c for (_, m), c in states.items() if m == 3),
            )
        p = 193 if end >= onset and (not periodic or (end - onset) % 16 < 8) else 0
        result = [reward * 200 ** (64 - end) - 200 ** (64 - start), 0, 0]
        for (_, m), c in states.items():
            for active, w in [(False, 200 - p), (True, p)]:
                if not w:
                    continue
                branch = (
                    ()
                    if len(tree) == 1
                    else (
                        (tree[1 + active],)
                        if len(tree) == 3
                        else (
                            tree[1 + active],
                            tree[3 + 2 * active],
                            tree[4 + 2 * active],
                        )
                    )
                )
                for i, v in enumerate(sub(end + 1, active, m, branch)):
                    result[i] += c * w * v
        return tuple(result)

    return sub


def family(policies, start, n, cyclic=False):
    out = [[0] * 3 for _ in policies]
    for onset in range(start, start + n):
        f = law(onset, cyclic)
        for dst, policy in zip(out, policies):
            for i, v in enumerate(f(0, False, 0, policy)):
                dst[i] += v
        f.cache_clear()
    return [tuple(Fraction(v, n * 200**64) for v in row) for row in out]


def run():
    a = json.load(open("fit.json"))["arrival"]["auto"]
    policies = [base, *pool()]
    assert len(policies) == 456 and len(set(policies)) == 456
    vals = list(
        zip(
            family(policies, 12, 25),
            family(policies, 12, 25, True),
            family(policies, 44, 16),
        )
    )
    assert vals[0][2] == (-3, 0, 0)

    def keep(i, banks):
        return all(vals[i][b][m] >= vals[0][b][m] for b in banks for m in (1, 2))

    def total(i):
        return sum(g[0] for g in vals[i])

    def describe(i):
        return dict(
            policy=policies[i],
            net=float(total(i)),
            by_bank=[[float(x) for x in row] for row in vals[i]],
        )

    late = [i for i in range(1, len(policies)) if vals[i][2][2] > 0]
    out = dict(legal=len(policies) - 1, late=len(late), original=describe(0))
    for name, banks in [("recurring", [1]), ("both", [0, 1])]:
        safe = [i for i in late if keep(i, banks)]
        winners = [i for i in safe if total(i) > total(0)]
        out[name] = dict(
            preserving=len(safe),
            improving=len(winners),
            best=describe(max(safe, key=total)) if safe else None,
        )
    for label in ("selected", "best_single", "unrestricted"):
        out[label] = describe(policies.index(tuple(a["search"][label]["policy"])))
    return out


if __name__ == "__main__":
    print(json.dumps(run(), indent=2))
