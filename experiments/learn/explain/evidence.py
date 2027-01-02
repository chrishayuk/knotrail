"""Infer input correspondences from outcomes alone. Synthetic finite observation circuits."""

import itertools, random, json
from collections import Counter
from fractions import Fraction
from functools import cache

n = 6
inputs = list(itertools.product(range(2), repeat=n))
order = list(itertools.permutations(range(n)))


def value(t, x):
    if type(t) == int:
        return x[t], 1
    op, a, b = t
    u, i = value(a, x)
    if (op == "&" and not u) or (op == "|" and u):
        return u, i
    v, j = value(b, x)
    return v, i + j


def rename(t, p):
    if type(t) == int:
        return p[t]
    return (t[0], rename(t[2], p), rename(t[1], p))


def retire(t):
    # A shared input may occur more than once. Never infer independence from port number.
    table = [value(t, x)[0] for x in inputs]
    return [
        i
        for i in range(n)
        if all(table[j] == table[j ^ (1 << (n - 1 - i))] for j in range(64))
    ]


def discover(f, g):
    # Only queries answers. The first proposal consistent with the accumulated
    # observations faces a separate universal counterexample check.
    lessons = [inputs[0], inputs[-1]]
    work = 0
    negatives = []
    left = {}
    right = {}
    for perm in order:
        for x in lessons:
            work += 1
            if x not in left:
                left[x] = value(f, x)[0]
            y = tuple(x[j] for j in perm)
            if y not in right:
                right[y] = value(g, y)[0]
            if left[x] != right[y]:
                break
        else:
            bad = counter(f, g, perm)
            if bad is None:
                return perm, work, negatives, len(left) + len(right)
            lessons.append(bad)
            negatives.append(bad)
    return None, work, negatives, len(left) + len(right)


def interpret(t, x):
    if type(t) == int:
        return x[t]
    a, b = interpret(t[1], x), interpret(t[2], x)
    return a * b if t[0] == "&" else max(a, b)


def counter(f, g, perm):
    if sorted(perm) != list(range(n)):
        raise ValueError("not bijective")
    for x in inputs:
        if interpret(f, x) != interpret(g, [x[j] for j in perm]):
            return x


def law(roots, nums):
    weights = Counter()
    for x in inputs:
        w = 1
        for v, a in zip(x, nums):
            w *= a if v else 4 - a
        weights[tuple(x[j] for j in roots)] += w
    return weights


def qualify(f, g, p, w):
    # The map must preserve the whole pushforward measure, including aliases.
    unchanged = all(w[x] == w[tuple(x[j] for j in p)] for x in inputs)
    diff = sum(w[x] * (interpret(f, x) - interpret(g, x)) for x in inputs)
    assert not unchanged or diff == 0
    return unchanged, diff


def main():
    rng = random.Random(74121)
    tot = Counter()
    examples = []
    laws = [
        law(range(n), [2] * n),
        law(range(n), [1, 3, 2, 2, 2, 2]),
        law([0, 0, 2, 3, 4, 5], [2] * n),
    ]
    for k in range(48):
        a, b, c, d, e, h = rng.sample(range(n), n)
        # Add one absorbed input and change branch order throughout the tree.
        op = rng.choice(["&", "|"])
        core = (op, ("&", a, b), ("|", c, ("&", d, e)))
        f = ("|", core, ("&", core, h))
        g = rename(core, rng.choice(order))
        p, work, negs, queries = discover(f, g)
        assert p and counter(f, g, p) is None
        assert retire(f) == [h] and len(retire(g)) == 1
        tot["irrelevant"] += 1
        tot["queries"] += queries
        tot["comparisons"] += work
        tot["refuted"] += len(negs)
        tot["changed_order_cost"] += any(
            value(core, x)[1] != value(rename(core, list(range(n))), x)[1]
            for x in inputs
        )
        tot["fuel_refusal"] += any(
            (value(core, x)[1] <= 2) != (value(rename(core, list(range(n))), x)[1] <= 2)
            for x in inputs
        )
        for name, w in zip(["iid", "shift", "alias"], laws):
            ok, diff = qualify(f, g, p, w)
            tot[name + "_certified"] += ok
            tot[name + "_diff"] += diff != 0
            tot[name + "_unresolved"] += not ok and diff == 0
            if diff and len(examples) < 3:
                examples.append(dict(name=name, f=f, g=g, p=p, diff=diff / 4096))
        if k < 12:
            impossible = g
            # A strict perturbation with different number of true assignments.
            impossible = ("&", impossible, retire(g)[0])
            assert sum(interpret(f, x) for x in inputs) != sum(
                interpret(impossible, x) for x in inputs
            )
            p0, bad_work, bad_negs, bad_queries = discover(f, impossible)
            assert p0 is None
            tot["negative_queries"] += bad_queries
            tot["negative_comparisons"] += bad_work
            tot["negative_refuted"] += len(bad_negs)
            tot["impossible"] += 1
    print(json.dumps(dict(results=tot, examples=examples), indent=2))


if __name__ == "__main__":
    main()
