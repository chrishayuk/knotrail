"""Transfer explanatory selection to unseen trees. No target-index predictor."""

import sys
from study import *

sys.path.insert(0, str(ROOT.parent / "strategy"))
from algebra_study import library, moves, verify, subst, leaves
from harness import fit, evaluate


def parts(t):
    if isinstance(t, str):
        return Counter()
    return Counter([t]) + parts(t[1]) + parts(t[2])


def attributes(a, b):
    x, y = parts(a), parts(b)
    return [
        sum((x - y).values()),
        sum((y - x).values()),
        int(a[0] == b[0]),
        int(a[1] == b[1]),
        int(a[2] == b[2]),
        int(Counter(leaves(a)) == Counter(leaves(b))),
        int(leaves(a) == leaves(b)),
        int(a[1] == b[2]),
        int(a[2] == b[1]),
        abs(len(leaves(a)) - len(leaves(b))),
    ]


def run():
    _, _, paths, work, pin = library()
    parents = list(paths)

    def index(ts):
        hits = {}
        attempts = 0
        for j, t in enumerate(ts):
            for r, p, n in moves(t):
                attempts += 1
                assert verify(t, n, [dict(path=list(p), rule=r)])
                hits.setdefault(n, set()).add(j)
        return hits, attempts

    ix, total = index(parents)
    rng = random.Random(3817)
    goals = [g for g in ix if g not in paths]
    rng.shuffle(goals)
    train = goals[: len(goals) // 2]
    test = goals[len(train) :]
    assert not set(train) & set(test)
    x = []
    y = []
    ids = []
    for i, g in enumerate(train):
        for j, t in enumerate(parents):
            x.append(attributes(t, g))
            y.append([(0, 0), (10 if j in ix[g] else -1, 0)])
            ids.append(i)
    model = fit("explanation", x, y, [[], [1]], ids, scope=pin)
    n = len(parents)
    best = max(range(n), key=lambda j: sum(j in ix[g] for g in train))
    env = dict(zip("abcd", "wxyz"))
    unseen = [subst(g, env) for g in test]
    renamed = [subst(t, env) for t in parents]
    feat = [attributes(t, g) for g in unseen for t in renamed]
    plans, reads = evaluate(model, feat)
    pred = []
    nearest = []
    for i in range(len(test)):
        order = list(range(n))
        rng.shuffle(order)
        pred.append(next((j for j in order if plans[i * n + j]), None))
        nearest.append(min(order, key=lambda j: sum(feat[i * n + j][:2])))
    # Only after final selections. This second index is also the amortised control.
    new, cost = index(renamed)
    assert all(new[h] == ix[g] for g, h in zip(test, unseen))

    def audit(js):
        hits = attempts = 0
        for j, target in zip(js, unseen):
            if j is None:
                continue
            for r, p, t in moves(renamed[j]):
                attempts += 1
                if t == target:
                    assert verify(renamed[j], target, [dict(path=list(p), rule=r)])
                    hits += 1
                    break
        return dict(hits=hits, attempts=attempts, abstain=js.count(None))

    def ceiling(j):
        return sum(j in new[g] for g in unseen)

    report = dict(
        parents=n,
        train=len(train),
        test=len(test),
        library_expansion=work,
        generator=total,
        learned=audit(pred),
        nearest=audit(nearest),
        training_fixed=audit([best] * len(test)),
        hindsight_fixed=max(map(ceiling, range(n))),
        uniform=sum(len(new[g]) for g in unseen) / n,
        exhaustive=len(test),
        index_build=cost,
        lookups=len(test),
        full_unindexed_work=cost * len(test),
        model=model,
        model_reads=reads,
        decisions=digest([unseen, pred, nearest]),
    )
    save("objectives.json", report)
    return report


if __name__ == "__main__":
    print({k: v for k, v in run().items() if k != "model"})
