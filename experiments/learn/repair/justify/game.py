from study import *
from verifier import certificate, child_outcome, wins


def verify(proposals, challenge):
    bank = []
    for path, score in challenge:
        b = board(path)
        for m, y in enumerate(score):
            if y != -2 and y != 1:
                bank.append((cells(b, m), path, m, y))

    def refute(tests):
        for data, p, m, y in bank:
            if tests <= data:
                assert child_outcome(board(p), m) == y
                return (p, m, y)

    final = []
    for r in proposals["rules"]:
        tests = tuple(map(tuple, r["tests"]))
        path, m = r["witness"]
        assert (
            set(tests) <= cells(board(path), m) and child_outcome(board(path), m) == 1
        )
        proof = certificate(tests)
        ce = refute(set(tests))
        assert not (ce and proof)
        deletions = []
        if proof:
            for k in range(len(tests)):
                drop = tests[:k] + tests[k + 1 :]
                deletions.append(
                    dict(
                        index=k,
                        still_proved=certificate(drop),
                        witness=refute(set(drop)),
                    )
                )
        final.append(dict(**r, certified=proof, counterexample=ce, deletions=deletions))
    return final


def incumbent(paths):
    # Frozen consumer sees only heights and cells. Pin checked on a copy.
    db = WORK / "incumbent.db"
    import shutil

    shutil.copyfile(ARCHIVE / "graphs/direct.db", db)
    meta = json.loads((ROOT.parent / "strategy/results/game.json").read_text())[
        "incumbent"
    ]
    x = []
    for path in paths:
        b = board(path)
        x.append(
            [len(col) for col in b]
            + [k for col in b for k in col + [0] * (6 - len(col))]
        )
    z = call([ARCHIVE / "bin/strategy", "read", db, meta["pin"]], x)
    return meta["pin"], [
        m if f[m] < 6 else next(k for k in order if f[k] < 6)
        for f, (m,) in zip(x, z["plans"], strict=True)
    ]


def canonical(p):
    b = board(p)
    return min(str(b), str(b[::-1]))


def allowed(length=4):
    out = set()
    for dx, dy in ((1, 0), (0, 1), (1, 1), (1, -1)):
        for j in range(length):
            hits = frozenset((dx * k, dy * k, 1) for k in range(-j, length - j) if k)
            if not any(x == 0 and y > 0 for x, y, _ in hits):
                out.add(hits)
    return out


def score(roots, rules, cert, fallback, cold=None):
    out = {}
    masks = {
        "original": [],
        "first": cert[:1],
        "pair": cert[:2],
        "all": cert,
        "support13": list(range(13)),
        "raw": list(range(len(rules))),
        "challenge_only": [i for i, r in enumerate(rules) if not r["counterexample"]],
        "damaged": cert[2:],
        "damaged_again": cert[1:],
        "restored": cert,
        "centre": [],
        "tactical": [],
    }
    masks.update({"cut" + str(i): [j for j in cert if j != i] for i in cert})
    paths = []
    offered = 0
    terms = 0
    active = Counter()
    atoms = [frozenset(map(tuple, r["tests"])) for r in rules]
    chain = ["original", "first", "pair", "all", "damaged", "damaged_again", "restored"]
    if cold:
        for k, row in zip(chain, cold, strict=True):
            masks[k] = [f["ordinal"] for f in row["conditions"]]
            for f in row["conditions"]:
                t = frozenset(map(tuple, f["tests"]))
                assert certificate(t) and t == atoms[f["ordinal"]]
                atoms[f["ordinal"]] = t
        pairs = Counter(f["pair"] for f in cold[3]["conditions"])
        for j, n in pairs.items():
            if n > 1:
                masks["pair_cut_" + str(j)] = [
                    f["ordinal"] for f in cold[3]["conditions"] if f["pair"] != j
                ]
        for b in [100000, 500000, 1000000, 1600000, 2000000, 4000000]:
            masks["budget_" + str(b)] = [i for i in cert if rules[i]["available"] <= b]
    credit = {k: [] for k in masks}
    changed_examples = []
    decisions = []
    for (path, scores), base in zip(roots, fallback, strict=True):
        b = board(path)
        valid = [k for k in order if len(b[k]) < 6]
        hits = {}
        instant = None
        for k in valid:
            table = cells(b, k)
            hits[k] = {i for i, a in enumerate(atoms) if a <= table}
            instant_win = wins({(x, y) for x, y, z in table if z == 1} | {(0, 0)})
            assert bool(hits[k].intersection(cert)) == instant_win
            if instant_win and instant is None:
                instant = k
            assert scores[k] == child_outcome(b, k)
            offered += 1
            terms += sum(len(atoms[i]) for i in cert)
        picks = {}
        for name, ids in masks.items():
            ans = next((k for k in valid if hits[k].intersection(ids)), base)
            if name == "tactical":
                ans = instant if instant is not None else base
            if name == "centre":
                ans = valid[0]
            picks[name] = ans
            credit[name].append(scores[ans])
            active[name] += ans != base
        assert (
            picks["all"] == picks["tactical"] == picks["support13"] == picks["restored"]
        )
        if (
            scores[picks["all"]] == 1
            and scores[picks["damaged"]] != 1
            and not changed_examples
        ):
            changed_examples.append([path, base, picks["all"], scores])
        decisions.append([picks[k] for k in chain])
        paths.append(
            [path, base, picks["all"], hits.get(picks["all"], set()).intersection(cert)]
        )

    def comparison(x, y):
        return dict(
            wins=y.count(1),
            gains=sum(a != 1 and b == 1 for a, b in zip(x, y)),
            losses=sum(a == 1 and b != 1 for a, b in zip(x, y)),
        )

    for name, a in credit.items():
        out[name] = dict(comparison(credit["original"], a), changed=active[name])
    obligations = {
        k: {j: comparison(credit[j], credit[k]) for j in chain[:i]}
        for i, k in enumerate(chain)
    }
    return dict(
        versions=digest(decisions),
        scores=out,
        obligations=obligations,
        withdrawal_witness=changed_examples,
        offers=offered,
        literal_upper=terms,
        decisions=digest([[p, b, m, sorted(s)] for p, b, m, s in paths]),
    )


def earlier(roots, atoms):
    # Test legal prefixes, once per reflected equivalence class. Positive check
    # is against the resulting board, including all directions.
    seen = set()
    agree = positive = 0
    for i, (path, _) in enumerate(roots):
        p = path[: (6 + 2 * (i % 15))]
        key = canonical(p)
        if key in seen:
            continue
        seen.add(key)
        b = board(p)
        for m in order:
            if len(b[m]) == 6:
                continue
            label = any(a <= cells(b, m) for a in atoms)
            mine = {
                (x, y)
                for x, col in enumerate(b)
                for y, who in enumerate(col)
                if who == 1
            }
            true = wins(mine | {(m, len(b[m]))})
            assert label == true
            positive += true
            agree += 1
    return dict(roots=len(seen), actions=agree, positives=positive)


def stage():
    r = json.loads((WORK / "nominations.json").read_text())
    samples = [unpack(x) for x in (WORK / "roots.txt").read_text().splitlines()]
    assert len(samples) == len({canonical(p) for p, v in samples}) == 12288
    challenge = samples[9216:10240]
    checks = verify(r, challenge)
    cert = [i for i, x in enumerate(checks) if x["certified"]]
    tests = [frozenset(map(tuple, checks[i]["tests"])) for i in cert]
    assert set(tests) == allowed() and cert == list(range(13))
    assert all(not certificate(c, 5) for c in tests)
    assert all(
        d["witness"] and not d["still_proved"]
        for i in cert
        for d in checks[i]["deletions"]
    )
    hold = samples[10240:]
    exposed = samples[2048:3072]
    pin, base = incumbent([p for p, _ in challenge + hold + exposed])
    choose = score(challenge, checks, cert, base[:1024])
    # Our mandate protects all prior wins; evaluate the alternative fallback.
    centre = choose["scores"]["centre"]
    assert centre["losses"] > 0
    meta = dict(
        incumbent=pin,
        source=r["source"],
        rules=checks,
        cert=cert,
        review=choose,
        historical=digest(challenge),
        verifier=hashlib.sha256((ROOT / "verifier.py").read_bytes()).hexdigest(),
    )
    save("assess.json", meta)
    db = WORK / "conditions.db"
    start = time.perf_counter()
    published = call([BIN / "obligations", "build", db], meta)
    build = time.perf_counter() - start
    start = time.perf_counter()
    cold = call([BIN / "obligations", "read", db], {})
    reopen = time.perf_counter() - start
    assert published["pins"] == [row["revision"] for row in cold]
    assert all(a["priority"] == order and a["fallback"] == pin for a in cold)
    assert [len(a["missing"]) for a in cold] == [0, 0, 0, 0, 2, 1, 0] and cold[5][
        "prior_ok"
    ]
    save("history.json", dict(**published, versions=cold))
    for rule in checks:
        rule["available"] = rule["probe"] + sum(
            d["attempts"] for d in r["layers"][: len(rule["atoms"]) - 1]
        )
    report = score(hold, checks, cert, base[1024:3072], cold)
    import sys

    start = time.perf_counter()
    response = call(
        [sys.executable, "-B", ROOT / "cold.py", BIN, WORK], [p for p, _ in hold]
    )
    save(
        "graph-cost.json",
        dict(build=build, reopen=reopen, replay=time.perf_counter() - start),
    )
    assert digest(response.pop("answers")) == report["versions"]
    report["replay"] = response
    report["previous_exposed"] = score(exposed, checks, cert, base[3072:], cold)[
        "scores"
    ]["all"]
    assert report["previous_exposed"]["wins"] == 848
    report["additional_training"] = extra(samples[3072:9216], hold, base[1024:3072])
    report["deadlines"] = {
        b: sum(checks[i]["available"] <= b for i in cert)
        for b in [100000, 500000, 1000000, 1600000, 2000000, 4000000]
    }
    report["latest_hit"] = max(checks[i]["available"] for i in cert)
    report["challenge_scores"] = choose["scores"]
    report["nominated"] = len(checks)
    report["refuted"] = sum(bool(c["counterexample"]) for c in checks)
    report["training"] = {k: r[k] for k in ["rows", "wins", "layers", "source"]}
    assert (
        report["obligations"]["damaged_again"]["damaged"]["losses"] == 0
        and report["obligations"]["damaged_again"]["all"]["losses"] > 0
    )
    report["earlier"] = earlier(hold, tests)
    report["five_invalidated"] = len(tests)
    save("game.json", report)
    return report


def extra(train, hold, base):
    """Exploratory equal-roots direct control, eventual win on every legal offer."""
    from harness import fit, evaluate

    def features(p):
        b = board(p)
        return [len(col) for col in b] + [
            v for col in b for v in col + [0] * (6 - len(col))
        ]

    y = [
        [
            (int(s[j if s[j] != -2 else next(k for k in order if s[k] != -2)] == 1), 0)
            for j in order
        ]
        for _, s in train
    ]
    # Each consecutive pair stays in one training block.
    model = fit(
        "additional",
        [features(p) for p, _ in train],
        y,
        [[k] for k in order],
        [i // 2 for i in range(len(train))],
        scope=digest(train),
    )
    v, tests = evaluate(model, [features(p) for p, _ in hold])
    scores = Counter()
    for (j,), (_, s), k in zip(v, hold, base, strict=True):
        m = j if s[j] != -2 else next(t for t in order if s[t] != -2)
        scores.update(
            wins=int(s[m] == 1),
            losses=int(s[k] == 1 and s[m] != 1),
            gains=int(s[k] != 1 and s[m] == 1),
        )
    return dict(pin=model["pin"], tests=tests, work=model["work"], scores=scores)
