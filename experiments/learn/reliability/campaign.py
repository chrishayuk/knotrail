"""Synthetic suppliers and offline paired scorer. All policy decisions are in Rust."""

import json, sys, subprocess, random, hashlib, tempfile, statistics, itertools
from pathlib import Path
from collections import Counter, defaultdict

sys.path.insert(0, str(Path("../persistence").resolve()))
from study import build
from smoke import call


def stream(seed, law):
    r = random.Random(seed)
    order = [0, 1, 2]
    r.shuffle(order)
    rows = []
    for i in range(96):
        t = r.choice([-1, 1])
        a = (
            0.975
            if i < 20
            else 0.975 - 0.925 * min(1, (i - 19) / 24) if i < 64 else 0.975
        )
        if law == "permanent" and i >= 64:
            a = 0.05
        if law == "stable":
            a = 0.975
        c = 0.15 if 24 <= i % 48 < 32 else 0.92
        rates = [a, 0.96, c] if law != "noise" else [0.5] * 3
        roots = [0, 1, 2]
        signs = [t if r.random() < x else -t for x in rates]
        if law in ["copy", "concealed"]:
            signs[2] = signs[0]
            if law == "copy":
                roots[2] = 0
        if law == "partial" and r.random() < 0.75:
            signs[2] = signs[0]
        band = [3, 18, 4]
        cost = [x + r.choice([-1, 0, 1]) for x in band]
        if law == "price" and i >= 48:
            cost = [x + 20 for x in cost]
        remap = {v: j + 1 for j, v in enumerate(order)}
        arrange = lambda a: [a[j] for j in order]
        rows.append(
            dict(
                target=t,
                signs=arrange(signs),
                fees=arrange(cost),
                band=arrange(band),
                roots=arrange([remap[x] for x in roots]),
            )
        )
    return rows, order


def dormant(seed, n, law):
    r = random.Random(seed)
    delay = r.randrange(1, max(2, 3 * n // 4))
    if law == "long":
        delay = 3 * n // 4
    if law == "never":
        delay = n
    if law == "soon":
        delay = 1
    return [
        (
            1
            if r.random() < (0.40 if law == "noise" else 0.97 if i >= delay else 0.025)
            else -1
        )
        for i in range(n)
    ]


def teaching():
    tr = [
        stream(50000 + i, ["stable", "return", "permanent", "noise", "copy"][i % 5])[0]
        for i in range(60)
    ]
    g = [
        dormant(
            60000 + n * 100 + i,
            n,
            ["return", "return", "return", "soon", "noise", "never"][i % 6],
        )
        for n in [8, 9, 10, 11, 48, 64]
        for i in range(48)
    ]
    return dict(sources=tr, recovery=g)


def execute(bin, db, inc, pin, requests):
    text = "".join(json.dumps(x) + "\n" for x in requests)
    out = subprocess.run(
        [bin, db, inc, pin], input=text, capture_output=True, text=True, check=True
    )
    lines = list(map(json.loads, out.stdout.splitlines()))
    assert len(lines) == len(requests)
    for r in lines:
        assert "error" not in r, r
    return lines


def panel():
    output = []
    for law in [
        "stable",
        "return",
        "permanent",
        "noise",
        "copy",
        "concealed",
        "price",
        "partial",
    ]:
        for i in range(48):
            s, o = stream(71000 + i, law)
            output.append((law, s, o))
    return output


def score_sources(panels, results):
    tables = defaultdict(lambda: defaultdict(Counter))
    traces = {}
    for (law, seq, order), result in zip(panels, results, strict=True):
        t = tables[law]
        out = result["out"]
        tr = out["trace"]
        assert len(tr) == len(seq)
        for step, s in zip(tr, seq):
            pull = step["pull"]
            assert len({s["roots"][a] for a in pull}) == len(pull)
            assert step["charged"] == sum(s["fees"][j] for j in pull)
            assert step["observed"] == [s["signs"][j] for j in pull]
            assert step["feedback"] == (
                s["target"] if step["audit"] or step["action"] else None
            )
        for k, stats in out.items():
            if k == "trace":
                continue
            arm = k[:-1] + "ABC"[order[int(k[-1])]] if k[-1].isdigit() else k
            for col, v in stats.items():
                if isinstance(v, list):
                    for i, c in enumerate(v):
                        t[arm][col + "ABC"[order[i]]] += c
                else:
                    t[arm][col] += v
        for i, step in enumerate(tr):
            phase = ["start", "decline", "reversed", "return"][
                0 if i < 20 else 1 if i < 44 else 2 if i < 64 else 3
            ]
            p = t["phase_" + phase]
            a = order.index(0)
            p.update(
                dict(
                    n=1,
                    readA=a in step["pull"],
                    confidentA=step["confidence"][a] > 2 / 3,
                    opposedA=step["confidence"][a] < 1 / 3,
                    opposite_used=len(step["pull"]) == 1
                    and a in step["pull"]
                    and step["action"] == -seq[i]["signs"][a],
                    correct=step["action"] == seq[i]["target"],
                    wrong=step["action"] == -seq[i]["target"],
                    inactive=step["action"] == 0,
                )
            )
        # Static choose-highest-posted-band arm. Check correspondence with scorer-only B.
        assert order[seq[0]["band"].index(max(seq[0]["band"]))] == 1
        traces.setdefault(law, dict(order=order, trace=tr))
    for t in tables.values():
        for x in t.values():
            for k in list(x):
                if isinstance(x[k], float):
                    x[k] = round(x[k], 6)
    return tables, traces


def cases():
    for law in ["soon", "long", "return", "never", "noise"]:
        for i in range(80):
            steps = dormant(80000 + i, 48, law)
            yield law, 1, [
                dict(earned=4 if x == 1 else -8, useful=x == 1) for x in steps
            ]
    for law in ["soon", "long", "return", "never", "noise"]:
        for i in range(80):
            seq = dormant(92000 + i, 48, law)
            yield "follow_" + law, 1, [
                dict(earned=4 if x == 1 else -8, useful=x == 1) for x in seq
            ]
    lex = json.load(open("fixtures/lexical.json"))
    events = lex["stalled"]
    assert len(events) == 273 and sum(len(x["records"]) for x in events) == 2993
    assert len({x["group"] for x in events}) == 29
    missing = 0
    for x in events:
        assert x["prior"] <= 2
        assert [r[1] for r in x["records"]] == list(range(12 - len(x["records"]), 12))
        for r in x["records"]:
            assert r[2:5] == [1, -1, "nonpositive"]
        if x["arm"] is None:
            missing += len(x["records"])
            assert all(r[-2:] == [None, None] for r in x["records"])
            continue
        yield "lex_" + x["world"], 0.125, [
            dict(earned=e + l, useful=l > 2) for *_, e, l in x["records"]
        ]
    assert missing == 0
    for domain, ix in [
        ("zero", range(64)),
        ("maths", [0, 1, 2, 3, 7, 8, 9, 10]),
        ("lex", range(10)),
    ]:
        rows = json.load(open("fixtures/" + domain + ".json"))
        # Both sides are possible behaviours. Neither is claimed to be correct.
        for i, j in itertools.permutations(range(len(rows)), 2):
            yield "060_" + domain, 1, [
                dict(
                    earned=4 if rows[i][a] == rows[j][a] else -8,
                    useful=rows[i][a] == rows[j][a],
                )
                for a in ix
            ]


def score_recovery(g, out):
    tables = defaultdict(lambda: defaultdict(Counter))
    for (law, fee, events), r in zip(g, out, strict=True):
        for k, s in r["out"].items():
            if k == "ceiling":
                continue
            t = tables[law][k]
            assert (
                k not in ["early", "learn", "periodic", "uniform"] or s["audits"] == 2
            )
            t.update(
                dict(
                    n=1,
                    net=s["net"],
                    audits=s["audits"],
                    uses=s["uses"],
                    recovered=(
                        s["recovered"]
                        if k == "uniform"
                        else s["first_return"] is not None
                    ),
                )
            )
    for t in tables.values():
        for x in t.values():
            for k in x:
                x[k] = round(x[k], 6)
    return tables


def campaign(w, old, d):
    inc = d / "old"
    db = d / "new"
    (past,) = call(
        old, inc, [dict(op="fit", training=build(31001, 32), check=build(31002, 16))]
    )
    assert past["pin"] == json.load(open("../persistence/result.json"))["fit"]["pin"]
    ask = lambda req: execute(w, db, inc, past["pin"], req)
    data = teaching()
    (fit,) = ask([dict(op="fit", data=data)])
    pin = fit["pin"]
    assert ask([dict(op="read", pin=pin)]) == [fit]
    panels = panel()
    g = list(cases())
    req = [dict(op="sources", rows=s, trace=True, pin=pin) for _, s, _ in panels]
    req += [dict(op="recovery", fee=f, events=e, pin=pin) for _, f, e in g]
    result = ask(req)
    assert result == ask(req)
    tables, traces = score_sources(panels, result[: len(panels)])
    return dict(
        model=fit,
        incumbent=past["pin"],
        sources=tables,
        recovery=score_recovery(g, result[len(panels) :]),
        receipts=hashlib.sha256(
            json.dumps(result, sort_keys=True).encode()
        ).hexdigest(),
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        print(json.dumps(campaign(*sys.argv[1:], Path(d)), sort_keys=True, indent=2))
