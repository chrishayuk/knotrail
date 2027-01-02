"""Bounded access, ranking and sharing under separate size conventions."""

from harness import WORK
from inherited import acquire
from itertools import product


def run():
    original = acquire(WORK)
    # Exact straight expression enumeration by response vector. Compress only
    # duplicate vectors at equal size with no side effects or resource state.
    grid = list(product((-1, 1), repeat=2))
    target = tuple(1 if x == y else -1 for x, y in grid)

    def combine(a, b, k):
        assert len(a) == len(b)

        def op(x, y):
            return [x + y, x - y, int(x == y), x + x][k]

        return tuple(map(op, a, b))

    def search(expand, grid=grid, target=target):
        layers = [
            {
                tuple(x for x, y in grid): "x",
                tuple(y for x, y in grid): "y",
                (0,) * len(grid): "0",
                (1,) * len(grid): "1",
            }
        ]
        logs = []
        for n in range(1, 5):
            next = {}
            attempts = 0
            for j in range(n):
                for a, left in layers[j].items():
                    for b, right in layers[n - 1 - j].items():
                        for k in range(3 + int(expand)):
                            attempts += 1
                            next.setdefault(
                                combine(a, b, k),
                                f"{['add','sub','eq','double'][k]}({left},{right})",
                            )
            layers.append(next)
            logs.append(
                dict(
                    size=n,
                    attempts=attempts,
                    signatures=len(next),
                    solution=next.get(target),
                )
            )
        return logs

    strict = search(False)
    extra = search(True)
    assert not any(r["solution"] for r in strict[:3]) and strict[3]["solution"]
    assert extra[2]["solution"]
    # Explicit shared output node instead of charging for two equality calls.
    x, y = tuple(zip(*grid))
    eq = combine(x, y, 2)
    result = combine(combine(eq, eq, 0), (1,) * 4, 1)
    assert result == target
    wider = list(product(range(-2, 3), repeat=2))
    labels = tuple(1 if x == y else -1 for x, y in wider)
    general = search(False, wider, labels)
    assert general[-1]["solution"]
    spurious = sum(
        int((int(x == y) - int(x == -y)) != t) for (x, y), t in zip(wider, labels)
    )
    return dict(
        wider=general,
        first_formula_errors=spurious,
        frozen=original,
        tree=strict,
        with_helper=extra,
        shared=dict(nodes=["eq(x,y)", "add(1,1)", "sub(2,one)"], values=result),
    )
