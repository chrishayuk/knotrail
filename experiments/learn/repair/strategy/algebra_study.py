from harness import WORK, ROOT, fit, evaluate, stale, digest
from lemma import freeze, verify, apply, subst, leaves
from search import moves
from collections import Counter
from itertools import permutations

import json, random, os, subprocess, shutil


def library():
    archive = Path(
        os.environ.get(
            "EXPLAIN",
            Path.home()
            / "chris-source/knotrail-learn-qualification/LEARN-INVENT-EXPLAIN-001-016",
        )
    )
    shutil.copyfile(archive / "study.db", WORK / "proof.db")
    law = json.loads(
        subprocess.check_output(
            [archive / "bin/learn-explain", "history", WORK / "proof.db"]
        )
    )
    assert law == json.loads(
        (ROOT.parents[1] / "explain/results/first.json").read_text()
    )
    src = freeze(law["left"])
    names = dict(zip(sorted(set(leaves(src))), "abcd"))
    base = subst(src, names)
    paths = {base: []}
    for k in range(1, len(law["steps"]) + 1):
        tr = law["steps"][:k]
        paths[apply(base, tr)] = tr
    proof = list(paths)
    fresh = {base: []}
    count = 0
    for depth in range(2):
        for t, tr in list(fresh.items()):
            if len(tr) != depth:
                continue
            for rule, site, new in moves(t):
                count += 1
                fresh.setdefault(new, tr + [dict(rule=rule, path=list(site))])
    for t, tr in fresh.items():
        paths.setdefault(t, tr)
    assert all(verify(base, t, tr) for t, tr in paths.items())
    return proof, fresh, paths, count, law["pin"]


from pathlib import Path


def draw(seed):
    rng = random.Random(seed)
    alphabet = [
        -128,
        -64,
        -32,
        -16,
        -9,
        -8,
        -4,
        -2,
        -1,
        0,
        1,
        2,
        4,
        8,
        9,
        16,
        32,
        64,
        127,
    ]
    seen = set()
    data = []
    while len(data) < 896:
        a, b, c, d = rng.choices(alphabet, k=4)
        if rng.randrange(2) == 1:
            d = -c + rng.choice([0, 0, 1, -1])
        if not -128 <= d <= 127 or (a, b, c, d) in seen:
            continue
        seen.add((a, b, c, d))
        data.append(((a, b, c, d), rng.randint(3, 8), rng.choice((1, 8))))
    return data


def features(r, mult):
    vals, fuel, price = r
    f = [fuel, price, mult]
    for v in vals:
        f.extend([int(v == 0), int(v < 0), abs(v).bit_length()])
    f.extend(int(a == -b) for i, a in enumerate(vals) for b in vals[:i])
    return f


def machine(t, x, mult):
    if isinstance(t, str):
        return x[t], 0
    a, w = machine(t[1], x, mult)
    if a is None:
        return None, w
    b, z = machine(t[2], x, mult)
    if b is None:
        return None, w + z
    n = a + b if t[0] == "+" else a * b
    return n if -128 <= n <= 127 else None, w + z + (1 if t[0] == "+" else mult)


def execute(plan, table, fuel):
    spent = 0
    for t in plan:
        val, c = table[t]
        if spent + c > fuel:
            return 0, fuel
        spent += c
        if val is not None:
            return 1, spent
    return 0, spent


def panel(data, terms, mult, shape=False):
    mapping = (
        {"a": ("*", "b", "c"), "b": "d", "c": "a", "d": "c"}
        if shape
        else {k: k for k in "abcd"}
    )
    expressions = {t: subst(t, mapping) for t in terms}
    rows = []
    for row in data:
        (a, b, c, d), fuel, price = row
        expected = (b * c) * d * (a + c) if shape else a * b * (c + d)
        table = {
            t: machine(expr, dict(zip("abcd", (a, b, c, d))), mult)
            for t, expr in expressions.items()
        }
        assert all(v is None or v == expected for v, _ in table.values())
        rows.append((features(row, mult), table, fuel, price, expected))
    return rows


def options(ts):
    z = list(ts)
    return [(z[0],), ()] + [(t,) for t in z[1:]] + list(permutations(z, 2))


def labels(rows, acts):
    out = []
    cost = 0
    for _, tbl, k, p, _ in rows:
        baseline = execute(acts[0], tbl, k)[0]
        y = []
        for plan in acts:
            ok, c = execute(plan, tbl, k)
            cost += c
            y.append((32 * ok - p * c, int(baseline and not ok)))
        out.append(y)
    return out, cost


def assess(choices, rows, proof, tests=0):
    c = Counter()
    counterexamples = []
    selected = Counter()
    for i, (plan, (_, tbl, k, p, target)) in enumerate(zip(choices, rows, strict=True)):
        before = execute([proof[0]], tbl, k)[0]
        ok, w = execute(plan, tbl, k)
        assert not ok or -128 <= target <= 127
        c.update(
            cases=1,
            served=ok,
            before=before,
            won=int(ok > before),
            lost=int(ok < before),
            fuel=w,
            net=32 * ok - p * w,
            decline=int(not plan),
            retained=int(proof[0] in plan),
            used_two=int(
                len(plan) > 1 and tbl[plan[0]][0] is None and tbl[plan[0]][1] < k
            ),
            interior=int(any(t in proof[1:-1] for t in plan)),
            attempt_two=int(len(plan) > 1),
        )
        if ok < before:
            counterexamples.append(i)
        selected[digest(plan)[:12]] += 1
    return dict(**c, tests=tests, examples=counterexamples, plans=selected)


def study():
    proof, fresh, paths, count, pin = library()
    samples = draw(17032)
    learn, recheck, hold = samples[:256], samples[256:384], samples[384:]
    full = list(paths)
    panels = {
        k: panel(hold, full, m, shape)
        for k, m, shape in [
            ("normal", 1, False),
            ("changed", 2, False),
            ("compound", 1, True),
        ]
    }

    def adjusted(data):
        return [(v, k + 3, p) for v, k, p in data]

    panels["adjusted"] = panel(adjusted(hold), full, 2)
    train = panel(learn, full, 1)
    more = panel(recheck, full, 2)
    arms = {}

    def run(
        name, terms, depth=4, allow_pair=True, free=False, mask=(), old=None, extra=()
    ):
        actions = options(terms) if allow_pair else options(terms)[: 1 + len(terms)]
        rows = train + list(extra)

        def inputs(data):
            return [
                [v if i not in mask else 0 for i, v in enumerate(r[0])] for r in data
            ]

        y, cost = labels(rows, actions)
        if free:
            y = [[(s, 0) for s, _ in r] for r in y]
        origins = list(range(len(train))) + [
            256 + (more.index(r) if r in more else feedback.index(r)) for r in extra
        ]
        model = fit(
            "algebra-" + name, inputs(rows), y, actions, origins, depth, old, scope=pin
        )
        report = dict(model=model, charged=cost, candidates=len(actions))
        for k, h in dict(**panels, screen=more, fit=rows).items():
            choices, n = evaluate(model, inputs(h))
            report[k] = assess(choices, h, proof, n)
        if not free:
            assert not report["fit"]["lost"]
        return report

    feedback = panel(adjusted(recheck), full, 2)
    arms["acquired"] = run("acquired", full)
    arms["fixed"] = run("fixed", full, 0)
    arms["fresh"] = run("fresh", list(fresh))
    arms["endpoints"] = run("endpoints", [proof[0], proof[-1]])
    arms["trace"] = run("trace", proof)
    arms["no_interior"] = run("nointerior", [t for t in full if t not in proof[1:-1]])
    arms["one"] = run("one", full, allow_pair=False)
    arms["permissive"] = run("permissive", full, free=True)
    arms["unpriced"] = run("unpriced", full, mask=[1])
    arms["no_relations"] = run("norelations", full, mask=range(15, 21))
    # Revisit only observed disqualifying rows on the second panel, never confirmation.
    old = arms["acquired"]
    errors = old["screen"]["examples"]
    arms["revision"] = run(
        "acquired", full, old=old["model"], extra=[more[i] for i in errors]
    )
    stale(old["model"])
    for name, h in panels.items():
        past, n = evaluate(old["model"], [r[0] for r in h], True)
        assert assess(past, h, proof, n) == old[name]
    arms["all_review"] = run("all_review", full, extra=more)
    initial = run("expanded", full)
    initial_choices, ic = evaluate(initial["model"], [r[0] for r in feedback])
    errors2 = assess(initial_choices, feedback, proof)["examples"]
    corrected = run(
        "expanded", full, old=initial["model"], extra=[feedback[i] for i in errors2]
    )
    stale(initial["model"])
    effects = {}
    for k, rows in panels.items():
        first, _ = evaluate(initial["model"], [r[0] for r in rows], True)
        latest, _ = evaluate(corrected["model"], [r[0] for r in rows])
        effects[k] = Counter()
        for p1, p2, (_, tbl, f, _, _) in zip(first, latest, rows):
            s1 = execute(p1, tbl, f)[0]
            s2 = execute(p2, tbl, f)[0]
            effects[k].update(
                switched=int(p1 != p2), gained=int(s2 > s1), lost=int(s2 < s1)
            )
    arms["expanded"] = corrected
    controls = {}
    efficient = sorted(fresh, key=lambda t: (len(leaves(t)), len(fresh[t])))
    for name, group in panels.items():
        oracle = []
        choices = []
        for _, tbl, k, p, _ in group:
            legal = [(t,) for t in full] + [()]
            before = execute((proof[0],), tbl, k)[0]
            oracle.append(
                max(
                    (z for z in legal if execute(z, tbl, k)[0] >= before),
                    key=lambda z: 32 * execute(z, tbl, k)[0]
                    - p * execute(z, tbl, k)[1],
                )
            )
            choices.append((efficient[0], proof[0]))
        controls[name] = {
            key: assess(plans, group, proof)
            for key, plans in [
                ("baseline", [(proof[0],)] * len(group)),
                ("minimum_size", choices),
                ("remembered", [(proof[3], proof[0])] * len(group)),
                ("oracle", oracle),
            ]
        }
    # Compare exact outcomes rather than comparing aggregate counts alone.
    matched = {}
    for k, h in panels.items():
        reads = [r[0] for r in h]
        choices, n = evaluate(old["model"], reads, True)

        def outcome(plan, r):
            _, table, fuel, price, _ = r
            ok, w = execute(plan, table, fuel)
            return ok, w, ok * 32 - w * price

        def differences(alt):
            totals = Counter()
            for a, b, r in zip(choices, alt, h, strict=True):
                x, w, s = outcome(a, r)
                y, z, t = outcome(b, r)
                totals.update(
                    distinct=int(a != b),
                    op_change=int(w != z),
                    learn_only=int(x > y),
                    other_only=int(y > x),
                    net=s - t,
                )
            return totals

        compared = {}
        for ctrl in ["fresh", "no_interior", "trace", "one", "unpriced"]:
            alt, _ = evaluate(arms[ctrl]["model"], reads)
            compared[ctrl] = differences(alt)
        flipped, _ = evaluate(
            old["model"], [x[:1] + [9 - x[1]] + x[2:] for x in reads], True
        )
        compared["flip_price"] = differences(flipped)
        matched[k] = compared
    return dict(
        matched=matched,
        pin=pin,
        moves=count,
        proof=proof,
        fresh=len(fresh),
        terms=[dict(term=t, path=tr) for t, tr in paths.items()],
        arms=arms,
        controls=controls,
        review_rows=errors,
        expanded_errors=errors2,
        revision_effects=effects,
        expanded_source=initial["model"],
    )
