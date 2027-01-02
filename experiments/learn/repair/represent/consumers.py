from evaluate import *


def opposition():
    # Exploratory endpoint supervision. Reuse the frozen representation only.
    lines = (WORK / "roots.txt").read_text().splitlines()

    def pairs(lines):
        for p, s in map(unpack, lines):
            b = board(p)
            for k in order:
                if s[k] != -2:
                    o = sample(p, k)
                    yield o, verify.win(o["facts"], k, len(b[k]), 2)

    x = list(pairs(lines[3072:9216]))
    q = list(pairs(lines[9216:10240]))
    parent = worker("deep", "inspect", {})
    z, _ = fit(
        "opponent", [x, q, []], True, finalists=[parent["plan"]], parent=parent["pin"]
    )
    tests = [dict(tests=[(a, b, 3 - c) for a, b, c in r["tests"]]) for r in z["rules"]]
    accepted = verify.certify(z["plan"], tests, 7, 6)
    pin = qualify(
        "opponent",
        accepted,
        "Historical only. Enemy would complete four at legal landing. 7x6.",
    )
    test = list(pairs(lines[12288:]))
    v, n = predict("opponent", pin, [o for o, y in test])
    return dict(
        pin=pin,
        certified=accepted,
        offers=len(v),
        selected=sum(v),
        errors=sum(a != y for a, (_, y) in zip(v, test)),
        tests=n,
    )


def synthetic(kind):
    rng = random.Random(15016)

    def sequence(n, lo, hi):
        out = []
        for _ in range(n):
            k = rng.randint(lo, hi)
            if kind == "numbers":
                a = k if rng.random() < 0.4 else k + rng.randint(-8, 8)
                facts = [[a, 0, 1]]
                y = a == k
            else:
                ids = [rng.randrange(5) for _ in range(k)]
                facts = [[i, 0, u] for i, u in enumerate(ids)]
                y = ids[-3] == 2
            out.append((dict(facts=facts, key=k), y))
        return out

    parts = [sequence(1024, 8, 19), sequence(512, 8, 19), sequence(512, 8, 19)]
    test = sequence(512, 30, 42)
    if kind == "numbers":
        test += [
            (dict(facts=[[-r["facts"][0][0], 0, 1]], key=-r["key"]), y) for r, y in test
        ]
    parent = worker("deep", "inspect", {})
    report = {}
    for k, params in [
        ("fresh", {}),
        (
            "supplied",
            dict(
                finalists=[[dict(op="Subtract", arg=0), dict(op="Read", arg=0)]],
                parent="supplied key difference",
            ),
        ),
        ("reuse", dict(finalists=[parent["plan"]], parent=parent["pin"])),
        ("raw", dict(finalists=[[dict(op="Read", arg=0)] * 2], parent="identity")),
    ]:
        name = kind + k
        z, _ = fit(
            name,
            [parts[0], parts[1], parts[1] + parts[2]] if params else parts,
            True,
            **params
        )
        # Laboratory shadow all pure proposals; no certification for these diagnostic arms.
        pin = qualify(
            name,
            list(range(len(z["rules"]))),
            "Synthetic " + kind + " shadow. Uncertified.",
        )
        v, n = predict(name, pin, [r for r, _ in test])
        score = dict(
            plan=z["plan"],
            pin=pin,
            offered=sum(v),
            correct=sum(a == y for a, (_, y) in zip(v, test)),
            tests=n,
            probes=load(name + "_fit")["probes"],
        )
        if kind == "tokens":
            score["shift_correct"] = sum(
                a == (r["facts"][-5][2] == 2) for a, (r, _) in zip(v, test)
            )
        report[k] = score
    return dict(cases=len(test), positives=sum(y for r, y in test), report=report)


def run():
    d = dict(
        opponent=opposition(), numbers=synthetic("numbers"), tokens=synthetic("tokens")
    )
    save("consumers.json", d)
    return d
