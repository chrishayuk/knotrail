"""Independent bit support, finite horizon. DAG identities are local to one onset."""

from functools import cache
from itertools import combinations, product
import json
from pathlib import Path

BASE = tuple(
    json.load(
        open(Path(__file__).resolve().parents[1] / "invent-control/original.json")
    )["policy"]
)
UNIT = 200**64


def pool():
    for n in (1, 2):
        for where in combinations(range(7), n):
            for args in product(range(0, 64, 4), repeat=n):
                q = list(BASE)
                for i, k in zip(where, args):
                    q[i] = k
                if all(q[i] != BASE[i] for i in where) and all(
                    q[j] > q[(j - 1) // 2] for j in range(1, 7)
                ):
                    yield tuple(q)


def enabled(t, start, cyclic):
    return t >= start and (not cyclic or (t - start) % 16 < 8)


def domain(start, cyclic, blocked=None):
    nodes = [(64, k, k) for k in range(4)]
    table = {}

    def intern(t, a, b):
        if a == b:
            return a
        key = (t, a, b)
        if key not in table:
            table[key] = len(nodes)
            nodes.append(key)
        return table[key]

    def compile_tree(q):
        seen = 0

        @cache
        def rec(t, i, active, mask):
            nonlocal seen
            if mask == 3 or t == 64:
                return mask
            clock = q[i] if i < 7 else 64
            if not active and t < clock:
                return rec(clock, i, False, mask)
            if t == clock:
                seen |= 1 << i

                def go(v):
                    return rec(t + 1, 2 * i + 1 + v, v, mask)

            else:

                def go(v):
                    return rec(t + 1, i, v, mask | (v << (t % 2)))

            lo = go(0)
            return (
                intern(t, lo, go(1))
                if t != blocked and enabled(t, start, cyclic)
                else lo
            )

        r = rec(0, 0, 0, 0)
        work = rec.cache_info().misses
        rec.cache_clear()
        return r, seen, work

    @cache
    def project(k, mode, erase):
        if k < 4:
            return (int(k != 0) + int(k == 3)) if mode else k
        t, a, b = nodes[k]
        return intern(
            -1 if erase else t, project(a, mode, erase), project(b, mode, erase)
        )

    @cache
    def support(k):
        if k < 4:
            return 0
        t, a, b = nodes[k]
        return (1 << t) | support(a) | support(b)

    # Integrate shared input once even if the two policies observe different ticks.
    # Also keep one real example per outcome class, including equal measured
    # endpoints but different latent lesson sets.
    @cache
    def joint(a, b):
        if a == b:
            return ()
        if a < 4 and b < 4:
            flags = (
                int(a != 0 and b == 0),
                int(a == 3 and b != 3),
                int(b != 0 and a == 0),
                int(b == 3 and a != 3),
                int(bool(a & ~b)),
                int(bool(b & ~a)),
            )
            return ((flags, UNIT, 0, a, b),)
        ta, x, y = nodes[a]
        tb, u, v = nodes[b]
        t = min(ta, tb)
        if ta > t:
            x = y = a
        if tb > t:
            u = v = b
        agg = {}
        for aa, bb, prob, bit in [(x, u, 7, 0), (y, v, 193, 1 << t)]:
            for key, m, w, ma, mb in joint(aa, bb):
                assert m % 200 == 0
                if key not in agg:
                    agg[key] = [0, w | bit, ma, mb]
                agg[key][0] += prob * (m // 200)
        return tuple((k, *v) for k, v in agg.items())

    def size():
        for f in [support, joint, project]:
            f.cache_clear()
        return len(nodes)

    return compile_tree, project, support, joint, size


def routes(q, onset, cyclic):
    """Exact possible three paid tests, including those after acquiring a child."""
    reached = 0
    todo = [0]
    while todo:
        j = todo.pop()
        reached |= 1 << j
        if j < 3:
            todo.append(2 * j + 1)
            if enabled(q[j], onset, cyclic):
                todo.append(2 * j + 2)
    return reached
