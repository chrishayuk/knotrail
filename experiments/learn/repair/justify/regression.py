"""Compare short opaque conjunctions with a separate brute force implementation."""

from study import *
from verifier import certificate


def check():
    for n in [63, 64, 65, 129]:
        rng = random.Random(n)
        rows = []
        for i in range(n):
            x = [j for j in range(8) if rng.randrange(2)]
            rows.append((x, {1, 4, 5} <= set(x) or {2, 6} <= set(x)))
        z = mine(rows, 8, 3)
        expected = {}
        for size in range(1, 5):
            for combo in itertools.combinations(range(8), size):
                hits = [i for i, (x, _) in enumerate(rows) if set(combo) <= set(x)]
                if len(hits) < 3 or any(not rows[i][1] for i in hits):
                    continue
                if not any(set(s) <= set(combo) for s in expected):
                    expected[combo] = (len(hits), hits[0])
        assert expected == {
            tuple(r["atoms"]): (r["support"], r["witness"]) for r in z["rules"]
        }
    assert not certificate([(1, 0, 1), (2, 0, 1), (3, 0, 2)])
    assert not certificate([(1, 0, 1), (2, 0, 1), (3, 0, 1)], 5)
    assert not mine([([1, 2, 3], True), ([1, 2, 3], False)], 4, 1)["rules"]
    print("Boundary, conflict and verifier checks passed")


if __name__ == "__main__":
    check()
