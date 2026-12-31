"""Post-fit one-parent development assay, six distinct utilities on identical offers."""

from harness import fit, evaluate
from algebra_study import moves, draw, execute, features, machine, verify
from lemma import freeze
from collections import Counter
import random


def profile(study):
    ts = [freeze(e["term"]) for e in study["terms"]]
    arcs = []
    work = 0
    for t in ts:
        near = set()
        for r, p, n in moves(t):
            assert verify(t, n, [dict(rule=r, path=list(p))])
            near.add(n)
            work += 1
        arcs.append(near)
    # Unavailable proof destinations are three edits away from the source.
    # They are assigned by an observable structural request index. Only
    # training responses expose the useful route.
    targets = sorted(set.union(*arcs) - set(ts), key=str)
    data = draw(27032)
    rng = random.Random(32017)
    scores = {
        k: []
        for k in [
            "execution",
            "discovery",
            "explanation",
            "repair",
            "resilience",
            "economic",
        ]
    }
    X = []
    charge = 0
    for i, row in enumerate(data):
        args, fuel, price = row
        values = dict(zip("abcd", args))
        key = rng.randrange(8)
        removed = rng.randrange(1, len(ts))
        goal = targets[key]
        X.append(features(row, 1) + [key, removed])
        table = {t: machine(t, values, 1) for t in set(ts).union(*arcs)}
        charge += sum(c for z, c in table.values())

        def use(t):
            return execute([t], table, fuel)

        baseline = use(ts[0])[0]
        for k in scores:
            scores[k].append([0])
        for j, t in enumerate(ts):
            z, c = use(t)
            entries = [
                z,
                int(not baseline and not z and any(use(n)[0] for n in arcs[j])),
                int(goal in arcs[j]),
                int(not baseline and z),
                int(use(ts[removed])[0] and j != removed and z),
                32 * z - price * c,
            ]
            for k, u in zip(scores, entries):
                scores[k][-1].append(u)
    out = {}
    for name, rows in scores.items():
        y = [[(s, 0) for s in row] for row in rows[:256]]
        m = fit(
            "dimension-" + name,
            X[:256],
            y,
            [[]] + [(t,) for t in ts],
            list(range(256)),
            depth=4,
            scope=study["pin"],
        )
        votes, tests = evaluate(m, X[384:])
        choices = [ts.index(p[0]) + 1 if p else 0 for p in votes]
        fixed = max(range(len(ts) + 1), key=lambda j: sum(row[j] for row in rows[:256]))
        test = rows[384:]
        out[name] = dict(
            learned=sum(row[j] for row, j in zip(test, choices)),
            fixed=sum(r[fixed] for r in test),
            oracle=sum(map(max, test)),
            tests=tests,
            model=m,
        )
    return dict(
        scores=out, neighbour_tests=work, offline_ops=charge, targets=targets[:8]
    )
