"""Independent deterministic fixture supplier and consumer of the dynamic worker."""

import random
from functools import lru_cache


@lru_cache(None)
def relation(a, b):
    def pairs(x):
        return [(i, j) for i in range(3) for j in range(3) if x & (1 << (3 * i + j))]

    return sum(
        1 << (3 * i + j)
        for i, j in {
            (p, s) for p, q in pairs(a) for second, s in pairs(b) if q == second
        }
    )


def score(domain, groups, point, edits):
    def read(item):
        col, n = item
        x = point[col]
        if domain == "arithmetic":
            return (x + 1) * (2**n) - 1
        if domain == "duel":
            return (x + 2 * n) % 13
        bits = f"{x:09b}"
        return int(bits[n:] + bits[:n], 2)

    def run(pair):
        first, second = map(read, pair)
        if pair in edits:
            first, second = [(first, second)[p] for p in edits[pair]]
        if domain == "arithmetic":
            return 2 * first - second
        if domain == "duel":
            return (
                2 * first + 1
                if first > second
                else first
                if first == second
                else -1 - second
            )
        return relation(first, second)

    return sum(run(pair) for group in groups for pair in group)


def world(seed, domain, mode, n, development=False):
    rng = random.Random(seed)
    nodes = []
    changes = {}
    counter = 0

    def arg(depth):
        nonlocal counter
        counter += 1
        return counter - 1, depth

    def add(first, second, role=None):
        nodes.append((first, second))
        if role is not None:
            changes[first, second] = [(1, 0), (1, 1)][role ^ (mode == "shift")]

    lo, hi = (1, 3) if development else (4, 7)
    for j in range(2 if mode == "wide" else 1):
        deep = rng.randint(lo, hi)
        shared = arg(deep)
        if mode in ("a", "b", "missing"):
            role = int(mode == "b")
            left, right = shared, arg(rng.randrange(deep))
            if role:
                left, right = right, left
            add(left, right, role)
            if mode != "missing":
                add(shared, arg(deep + 1)) if role == 0 else add(arg(deep + 1), shared)
        else:
            add(shared, arg(rng.randrange(deep)), 0)
            add(arg(rng.randrange(deep)), shared, 1)
    # Shared shallow inputs, tied depths, unshared long paths and mixed arities.
    while len(nodes) + 2 <= n:
        d = rng.randrange(hi + 1)
        u = arg(d)
        add(u, arg(d + rng.randrange(2)))
        add(arg(d + rng.randrange(2)), u)
        if len(nodes) < n:
            add(arg(rng.randrange(hi + 1)), arg(rng.randrange(hi + 1)))
    while len(nodes) < n:
        add(arg(1), arg(0))
    rng.shuffle(nodes)
    groups = []
    while nodes:
        size = rng.randint(1 if development else 3, 4 if development else 11)
        groups.append(nodes[:size])
        nodes = nodes[size:]

    def point(held):
        if domain == "arithmetic":
            limits = (33, 96) if held else (1, 32)
        elif domain == "duel":
            limits = (0, 12)
        else:
            limits = (1, 510)
        return [rng.randint(*limits) for _ in range(counter)]

    teach = [point(False) for _ in range(10)]
    held = [point(True) for _ in range(32)]
    assert not set(map(tuple, teach)).intersection(map(tuple, held))
    labels = [score(domain, groups, p, changes) for p in teach]
    test = [score(domain, groups, p, changes) for p in held]
    before = [score(domain, groups, p, {}) for p in held]
    assert labels != [score(domain, groups, p, {}) for p in teach]
    return dict(
        domain=domain, salt=seed, groups=groups, points=teach, answers=labels
    ), dict(
        held=held,
        expected=test,
        before=before,
        wiring=[
            [i, list(changes[p])]
            for i, p in enumerate(p for group in groups for p in group)
            if p in changes
        ],
    )
