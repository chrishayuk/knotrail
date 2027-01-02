"""Exposed QLM exchange and independently generated Connect Four rules control."""

import json, os
from pathlib import Path
from collections import defaultdict, Counter
from harness import fit, evaluate, digest, WORK


def game():
    # Independent list-of-columns adjudication. No Zero API or board encoding.
    order = [3, 2, 4, 1, 5, 0, 6]

    def win(b, c):
        i = len(b[c]) - 1
        who = b[c][i]
        for dx, dy in ((1, 0), (0, 1), (1, 1), (1, -1)):
            total = 1
            for k in [-1, 1]:
                x, y = c + k * dx, i + k * dy
                while 0 <= x < 7 and 0 <= y < len(b[x]) and b[x][y] == who:
                    total += 1
                    x += k * dx
                    y += k * dy
            if total >= 4:
                return True
        return False

    def score(b, c, n, restricted):
        b[c].append(n % 2 + 1)
        if win(b, c):
            result = 1
        elif n == 41:
            result = 0
        else:
            choices = [j for j in order if len(b[j]) < 6]
            if restricted and n % 2:
                choices = choices[:1]
            result = -max(score(b, m, n + 1, restricted) for m in choices)
        b[c].pop()
        return result

    X = []
    legal = []
    teacher = []
    result = []
    paths = []
    origins = set()
    for text in (WORK / "roots.txt").read_text().splitlines():
        path, line = text.split(" ", 1)
        values = json.loads("[" + line.replace("] [", "],[") + "]")
        b = [[] for _ in range(7)]
        for i, m in enumerate(map(int, path)):
            assert len(b[m]) < 6
            b[m].append(i % 2 + 1)
            assert not win(b, m)
        assert len(path) == 36
        identity = min(str(b), str(b[::-1]))
        assert identity not in origins
        origins.add(identity)
        moves = [k for k in order if len(b[k]) < 6]
        for k in range(2):
            assert values[k] == [
                score(b, m, 36, k) if m in moves else -2 for m in range(7)
            ]
        paths.append(path)
        X.append(
            [len(col) for col in b]
            + [v for col in b for v in col + [0] * (6 - len(col))]
        )
        legal.append(moves)
        teacher.append(values[0])
        result.append(values[1])
    assert len(X) == 3072
    first = range(512)
    extra = range(512, 1024)
    hold = range(1024, 2048)
    offers = [[i] for i in order]

    def direct(i, m):
        return m if m in legal[i] else legal[i][0]

    def teach(name, ids):
        # Ordinary labels are all minimax-optimal moves, with tied moves credited equally.
        y = [
            [(int(teacher[i][direct(i, m)] == max(teacher[i])), 0) for m in order]
            for i in ids
        ]
        return fit(
            name,
            [X[i] for i in ids],
            y,
            offers,
            list(ids),
            scope=digest([paths[i] for i in ids]),
        )

    incumbent = teach("direct", first)
    plain = teach("additional", range(1024))
    pred, checks = evaluate(incumbent, X)
    base = [direct(i, m) for i, (m,) in enumerate(pred)]
    feat = [x + [b] for x, b in zip(X, base)]

    def assess(m, ids, patch=True, certify=False):
        plans, n = evaluate(m, [(feat if patch else X)[i] for i in ids])
        c = Counter()
        changed = []
        if certify:
            passed = 0
            for j, i in enumerate(ids):
                node = m["tree"]
                allowed = set()
                while "Test" in node:
                    field, val, l, r = node["Test"]
                    if feat[i][field] == val:
                        if field >= 50 and val == 13:
                            allowed.add((field - 50) // 16)
                        node = l
                    else:
                        node = r
                if plans[j] and plans[j][0] not in allowed:
                    plans[j] = ()
                elif plans[j]:
                    passed += 1
            c["certified_uses"] = passed
        for i, plan in zip(ids, plans, strict=True):
            j = plan[0] if plan else None
            l = base[i]
            a = (j if j in legal[i] else l) if patch else direct(i, j)
            old, new = result[i][l], result[i][a]
            c.update(
                cases=1,
                incumbent=int(old == 1),
                wins=int(new == 1),
                new=int(old != 1 and new == 1),
                lost=int(old == 1 and new != 1),
                credit=new - old,
                changes=int(a != l),
                teacher_agreement=int(teacher[i][a] == max(teacher[i])),
                teacher_possible=int(max(teacher[i]) == 1),
                possible=int(max(result[i]) == 1),
            )
            if old != new:
                changed.append([i, l, a, old, new])
        return dict(**c, changes_by_root=changed, tests=n)

    report = {"additional": dict(model=plain, test=assess(plain, hold, False))}
    for name, kind, depth in [
        ("teacher_only", 0, 4),
        ("ordinary_credit", 1, 4),
        ("protected", 2, 4),
        ("constant", 2, 0),
    ]:

        def label(i, j, kind=kind):
            old = base[i]
            new = j if j in legal[i] else old
            old_win = result[i][old] == 1
            new_win = result[i][new] == 1
            if kind == 0:
                return (int(teacher[i][new] == max(teacher[i])), 0)
            return (
                int(new_win) - int(old_win),
                int(kind == 2 and old_win and not new_win),
            )

        y = [[label(i, j) for j in [None] + order] for i in extra]
        m = fit(
            "game-" + name,
            [feat[i] for i in extra],
            y,
            [[]] + offers,
            list(extra),
            depth,
            scope=[incumbent["pin"], digest(paths[512:1024])],
        )
        train = assess(m, extra)
        if kind == 2:
            assert train["lost"] == 0
        report[name] = dict(model=m, train=train, test=assess(m, hold))
        if name == "protected":
            original = m
    more = range(2048, 3072)
    report["additional"]["fresh"] = assess(plain, more, False)
    report["protected"]["fresh"] = assess(original, more)

    # Enumerate the feature vocabulary from board geometry. Each valid
    # segment has three cells encoded in base three. The learner sees
    # all categorical levels, without a flag indicating a winning level.
    def patterns(x):
        for c in range(7):
            for dx, dy in ((1, 0), (0, 1), (1, 1), (1, -1)):
                for slot in range(4):
                    val = 0
                    for k in range(-slot, 4 - slot):
                        u = c + k * dx
                        v = x[c] + k * dy
                        if not (0 <= u < 7 and 0 <= v < 6):
                            val = -1
                            break
                        if k:
                            val = val * 3 + x[7 + 6 * u + v]
                    yield val

    feat = [x + list(patterns(x)) for x in feat]
    y = [[label(i, j, 2) for j in [None] + order] for i in extra]
    geom = fit(
        "geometry",
        [feat[i] for i in extra],
        y,
        [[]] + offers,
        list(extra),
        4,
        scope=[incumbent["pin"], digest(paths[512:1024])],
    )
    report["geometry"] = dict(
        model=geom,
        train=assess(geom, extra),
        fresh=assess(geom, more),
        verified=assess(geom, more, certify=True),
    )
    assert report["geometry"]["verified"]["lost"] == 0
    # Supplied all-line rule. The same indicator is computed directly on
    # the board. Validate every triggering action is terminal.
    direct_wins = Counter()
    for i in more:
        opportunities = [
            m for m in order if 13 in feat[i][50 + 16 * m : 50 + 16 * (m + 1)]
        ]
        board = [[] for _ in range(7)]
        for j, digit in enumerate(paths[i]):
            board[int(digit)].append(j % 2 + 1)
        for m in opportunities:
            assert m in legal[i]
            board[m].append(1)
            assert win(board, m) and result[i][m] == 1
            board[m].pop()
        a = opportunities[0] if opportunities else base[i]
        old = result[i][base[i]]
        direct_wins.update(
            gained=int(result[i][a] > old and result[i][a] == 1),
            lost=int(old == 1 and result[i][a] != 1),
            wins=int(result[i][a] == 1),
            switched=int(a != base[i]),
        )
    return dict(
        all_immediate=direct_wins,
        incumbent=incumbent,
        incumbent_tests=checks,
        roots=digest(paths),
        teacher_work=(WORK / "search.txt").read_text().strip(),
        arms=report,
    )


def lexical():
    d = Path(os.environ.get("LEX", "/private/tmp/qlm-lex-learn-20261231"))

    def read(k):
        return [json.loads(l) for l in (d / (k + ".jsonl")).read_text().splitlines()]

    teaching = read("fit")
    pred = read("predict")
    assert not any("gain" in r for r in pred)
    assert {r["group"] for r in teaching}.isdisjoint(r["group"] for r in pred)
    assert len({(r["pin"], r["permission"]) for r in teaching + pred}) == 1

    def group(rows):
        events = defaultdict(dict)
        for row in rows:
            i = int(row["arm"][1:])
            assert i not in events[row["event"]]
            events[row["event"]][i] = row
        # Seven exposed predecision features per available offer. Missing is distinct.
        vec = [
            [v for j in range(11) for v in m.get(j, {}).get("attrs", [-1] * 7)]
            for m in events.values()
        ]
        return events, vec

    e, x = group(teaching)
    _, tx = group(pred)

    def rewards(events):
        return [
            [0] + [m.get(j, {}).get("gain", 0) for j in range(11)]
            for m in events.values()
        ]

    actions = [[]] + [[j] for j in range(11)]
    labels = rewards(e)
    trials = {}
    for name, protect, depth in [
        ("fixed", True, 0),
        ("free", False, 4),
        ("protected", True, 4),
    ]:
        y = [[(v, int(protect and v < 0)) for v in row] for row in labels]
        m = fit(
            "lex-" + name,
            x,
            y,
            actions,
            [int(next(iter(z.values()))["group"][1:]) for z in e.values()],
            depth,
            scope=[teaching[0]["pin"], teaching[0]["permission"]],
        )
        decisions, work = evaluate(m, tx)
        train, _ = evaluate(m, x)
        trials[name] = dict(model=m, test=decisions, train=train, checks=work)
    # Labels first become accessible after all cold decisions have been made.
    target = read("check")
    assert [{k: v for k, v in r.items() if k != "gain"} for r in target] == pred
    q, _ = group(target)

    def assess(plans, events):
        vals = []
        invoked = 0
        for p, z in zip(plans, events.values(), strict=True):
            if p and p[0] in z:
                vals.append(z[p[0]]["gain"])
                invoked += 1
            else:
                vals.append(0)
        return dict(
            n=len(vals),
            invoked=invoked,
            won=vals.count(1),
            lost=vals.count(-1),
            net=sum(vals),
        )

    for name, t in trials.items():
        t["decisions"] = digest(t["test"])
        t["train"] = assess(t["train"], e)
        t["test"] = assess(t["test"], q)
        if name != "free":
            assert not t["train"]["lost"]
    return dict(
        arms=trials,
        available=sum(max(a) for a in rewards(q)),
        fixed_comparisons=[assess([p] * len(q), q) for p in actions],
    )
