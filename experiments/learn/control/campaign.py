"""Finite environments and independent accounting. Rust owns the decision programmes."""

import subprocess, sys, tempfile, random, json, gzip, hashlib, itertools, math
from collections import Counter
from pathlib import Path


def stream(seed, family):
    r = random.Random(seed)
    z = r.random()
    onset = {
        "early": 4 + int(z * 8),
        "inside": 12 + int(z * 25),
        "late": 44 + int(z * 16),
        "beyond": 61 + int(z * 3),
        "absent": 64,
        "cycles": 12 + int(z * 25),
    }[family]

    def ready(t):
        return t >= onset and (family != "cycles" or (t - onset) % 16 < 8)

    return sum(int(ready(t) and r.random() < 0.965) << t for t in range(64))


def peers(seed, family):
    r = random.Random(seed)
    dup = r.randrange(2)
    out = []
    for t in range(96):
        a = r.random() < 0.80
        independent = r.random() < 0.80
        if family == "reverse" and t >= 48:
            independent = not independent
        if family == "noise" and t >= 48:
            independent = r.random() < 0.50
        i = dup ^ int(family in ("swap", "visible_swap") and t >= 48)
        b = [independent, independent]
        b[i] = a
        origin = 1 << i
        if family == "both":
            b = [a, a]
            origin = 3
        declared = origin if family in ("visible", "visible_swap", "both") else 0
        out.append(int(a) + 2 * b[0] + 4 * b[1] + 8 * origin + 32 * declared)
    return out


def data():
    return dict(
        times=[
            stream(11000 + i, ["inside", "inside", "cycles", "absent"][i % 4])
            for i in range(160)
        ],
        signals=[
            peers(13000 + i, ["hidden", "swap", "visible_swap", "noise"][i % 4])
            for i in range(96)
        ],
    )


def trial(w, db):
    train = json.dumps(dict(op="fit", data=data())) + "\n"
    pin = subprocess.check_output([w, db], input=train, text=True).strip()
    copy = subprocess.check_output(
        [w, str(db) + ".two"], input=train, text=True
    ).strip()
    assert pin == copy

    def ask(req, verify=False):
        raw = subprocess.check_output(
            [w, db, pin] + (["verify"] if verify else []),
            input="".join(json.dumps(x) + "\n" for x in req),
            text=True,
        )
        rows = list(map(json.loads, raw.splitlines()))
        assert len(rows) == len(req)
        return rows

    assert subprocess.run([w, db, "wrong"], capture_output=True).returncode != 0
    (desc,) = ask([dict(op="read")], True)
    assert ask([dict(op="read")]) == [desc]
    assert (
        subprocess.run([w, db], input=train, text=True, capture_output=True).returncode
        != 0
    )
    paths = [p for n in range(4) for p in itertools.product([False, True], repeat=n)]
    route = ask([dict(op="next", observations=p) for p in paths])
    for p, s in zip(paths, route, strict=True):
        i = 0
        for x in p:
            i = i * 2 + 1 + int(x)
        assert s["next"] == (None if len(p) == 3 else desc["tree"]["adaptive"][i])

    def paired(base, alternatives, ids):
        return ask(
            [
                dict(
                    op="compare",
                    baseline=list(zip(ids, base, strict=True)),
                    proposals=alternatives,
                )
            ]
        )[0]

    def evaluate(op, cases):
        req = [dict(op=op, rows=g) for g in cases.values()]
        results = ask(req)
        assert results == ask(req)
        report = {}
        for name, rows in zip(cases, results, strict=True):
            arms = list(rows[0])
            ids = [str(j) for j in range(len(rows))]
            values = {k: [x[k]["net"] for x in rows] for k in arms}
            if op == "waiting":
                for x in rows:
                    for metric in ["net", "uses", "bad", "good", "audits"]:
                        assert x["learned"][metric] == x["denied"][metric]
                    assert x["denied"]["acquired"] == 0
                    assert all(
                        v["child_correct"] == v["child_tests"] == 2 * v["acquired"]
                        for k, v in x.items()
                        if k != "random"
                    )
                ref = "learned"
            else:
                for x in rows:
                    assert all(
                        v["paid"] == 96
                        for k, v in x.items()
                        if k not in ["primary", "optional"]
                    )
                    assert all(
                        v["correct"] + v["wrong"] + v["suppressed"] == 96
                        for v in x.values()
                    )
                    assert all(
                        v["net"] == 16 * v["correct"] - 32 * v["wrong"] - v["paid"]
                        for v in x.values()
                    )
                for x in rows:
                    x["uniform"] = {
                        m: (val + x["second"][m]) / 2 for m, val in x["first"].items()
                    }
                arms.append("uniform")
                values["uniform"] = [x["uniform"]["net"] for x in rows]
                ref = "delta"
            totals = {
                a: {k: round(math.fsum(x[a][k] for x in rows), 6) for k in rows[0][a]}
                for a in arms
            }
            report[name] = dict(
                total=totals, against_learned=paired(values[ref], values, ids)
            )
        return (
            report,
            hashlib.sha256(json.dumps(results, sort_keys=True).encode()).hexdigest(),
        )

    times = {
        k: [stream(21000 + i, k) for i in range(128)]
        for k in ["early", "inside", "cycles", "late", "beyond", "absent"]
    }
    signals = {
        k: [peers(23000 + i, k) for i in range(128)]
        for k in [
            "hidden",
            "visible",
            "swap",
            "visible_swap",
            "both",
            "noise",
            "reverse",
        ]
    }
    waiting, wh = evaluate("waiting", times)
    source, sh = evaluate("sources", signals)
    for arm, values in waiting["beyond"]["total"].items():
        if arm != "historical":
            assert values == waiting["absent"]["total"][arm]
    assert source["hidden"]["total"]["delta"] == source["visible"]["total"]["delta"]
    assert source["visible"]["total"]["declared"]["duplicates"] == 0
    return dict(
        model=desc,
        waiting=waiting,
        sources=source,
        hashes=[wh, sh],
        zero=zero(paired),
        qlm=qlm(paired),
    )


def zero(paired):
    d = json.load(gzip.open("fixtures/zero.json.gz"))
    rows = d["rows"]
    ids = [d["sha256"] + "/" + str(i) for i in range(len(rows))]
    result = dict(active=sum(x[0] for x in rows), cases=len(rows))
    names = ["incumbent", "full", "half", "expanded", "selective"]
    for label, idx in [("immediate", 1), ("guarantee", 2)]:
        table = {arm: [x[j][idx] for x in rows] for j, arm in enumerate(names, 1)}
        result[label] = paired(table["incumbent"], table, ids)
    for j, arm in enumerate(names, 1):
        result[arm] = dict(
            changed=sum(x[1][0] != x[j][0] for x in rows),
            same_root_gain=sum(x[1][0] == x[j][0] and x[j][2] > x[1][2] for x in rows),
            same_root_loss=sum(x[1][0] == x[j][0] and x[j][2] < x[1][2] for x in rows),
            wins=sum(x[j][2] for x in rows),
        )
    a, b, c = [{i for i, x in enumerate(rows) if x[j][2]} for j in [1, 2, 4]]
    result.update(
        available_full=len(b - a),
        kept_by_judge=len((b - a) & c),
        unique_to_judge=len(c - (a | b)),
        lost_both=len(a - (b | c)),
        either=len(a | b),
    )
    return result


def qlm(paired):
    d = json.load(gzip.open("fixtures/qlm.json.gz"))["rows"]
    rows = d["rows"]
    ids = [x[0] + "/" + x[1] for x in rows]
    names = [
        "frequency",
        "context",
        "pooled",
        "joint",
        "sparse",
        "dense",
        "right1",
        "right3",
    ]
    out = dict(
        cases=len(rows),
        covered=sum(x[2] for x in rows),
        groups=len(set(x[0] for x in rows)),
        selected=Counter(str(x[3]) for x in rows),
    )
    for label, idx in [("exact", 0), ("bits", 1)]:
        table = {k: [x[j][idx] for x in rows] for j, k in enumerate(names, 4)}
        out[label] = paired(table["frequency"], table, ids)
    out["changes"] = {}
    for k, (correct, changed, gain, loss) in d["author"].items():
        assert (
            gain == out["exact"][k]["improved"] and loss == out["exact"][k]["degraded"]
        )
        assert correct == sum(x[4 + names.index(k)][0] for x in rows)
        out["changes"][k] = [correct, changed]
    out["available_right_union"] = sum(any(x[j][0] for j in (10, 11)) for x in rows)
    out["unused_available"] = sum(not x[5][0] and (x[10][0] or x[11][0]) for x in rows)
    out["context_vs_sparse"] = paired(
        [x[8][0] for x in rows], {"context": [x[5][0] for x in rows]}, ids
    )["context"]
    return out


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        print(
            json.dumps(trial(sys.argv[1], Path(d) / "graph"), indent=2, sort_keys=True)
        )
