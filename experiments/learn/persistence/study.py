"""Supply streams, keep later outcomes outside the worker, score paired controls."""

from collections import Counter, defaultdict
from pathlib import Path
import random, tempfile, json, sys, hashlib
from smoke import call


def build(seed, count):
    r = random.Random(seed)
    result = []

    def sign():
        return r.choice([-1, 1])

    def noisy(t, accuracy):
        return t if r.random() < accuracy else -t

    def add(name, i, rows, pair=False):
        key = f"{seed}-{'pair' if pair else name}-{i}/{name}"
        result.append(dict(id=key, rows=rows))

    for i in range(count):
        for lasting in [False, True]:
            rows = []
            for j in range(18):
                t = -1 if lasting and j >= 6 else 1
                first = -1 if j == 6 else t
                second = (
                    (-1 if i % 2 else t) if j == 6 else (1 if j < 6 else noisy(t, 0.88))
                )
                rows.append(
                    dict(
                        first=first,
                        second=second,
                        price=1 if j <= 6 else r.choice([1, 3]),
                        target=t,
                    )
                )
            add("persistent" if lasting else "temporary", i, rows, True)
        for name in [
            "stable",
            "return",
            "noise",
            "drift",
            "delayed",
            "reversed_sensor",
        ]:
            s = sign()
            rows = []
            for j in range(18):
                t = s
                if name == "return" and 6 <= j < 12:
                    t = -s
                if name == "drift":
                    t = noisy(s, 1 - j / 17)
                if name == "noise":
                    t = sign()
                first = noisy(t, 0.88)
                if name == "noise":
                    first = sign()
                if name == "delayed":
                    first = sign()
                    t = rows[j - 3]["first"] if j >= 3 else sign()
                second = sign() if name == "noise" else noisy(t, 0.90)
                if name == "reversed_sensor":
                    if seed != 31003:
                        break
                    second = -second
                rows.append(
                    dict(first=first, second=second, price=r.choice([1, 3]), target=t)
                )
            if rows:
                add(name, i, rows)
    return result


def ask(binary, db, pin, groups):
    requests = []
    rows = []
    for g in groups:
        h = []
        for s in g["rows"]:
            h.append(s["first"])
            requests.append(dict(op="quote", pin=pin, history=h[:], price=s["price"]))
            rows.append(s)
    quoted = call(binary, db, requests)
    answers = []
    for req, e, s in zip(requests, quoted, rows, strict=True):
        a = dict(req, op="answer")
        if e["quote"]["buy"]:
            a["second"] = s["second"]
        answers.append(a)
    receipt = call(binary, db, answers)
    assert receipt == call(binary, db, answers)
    for q, a in zip(quoted, receipt, strict=True):
        assert q["pin"] == a["pin"] == pin and q["quote"] == a["quote"]
        assert a["charged"] == q["quote"]["price"] * q["quote"]["buy"]
    return receipt


def value(a, t):
    return 0 if not a else 4 if a == t else -8


def vote(h):
    return (sum(h) > 0) - (sum(h) < 0)


def metrics(rows, actions, buy):
    c = Counter(
        dict(
            net=0,
            correct=0,
            wrong=0,
            declined=0,
            bought=0,
            spent=0,
            repairs=0,
            damage=0,
            switches=0,
            reactivations=0,
            reactivated_rounds=0,
            resumed=0,
        )
    )
    state = 1
    seen = {1}
    last = None
    for s, a, b in zip(rows, actions, buy, strict=True):
        t = s["target"]
        c["correct"] += a == t
        c["wrong"] += bool(a and a != t)
        c["declined"] += not a
        c["bought"] += b
        c["spent"] += b * s["price"]
        c["net"] += value(a, t) - b * s["price"]
        c["repairs"] += a == t and t != 1
        c["damage"] += a != t and t == 1 and a != 0
        c["resumed"] += last == 0 and a != 0
        last = a
        if a and a != state:
            c["switches"] += 1
            c["reactivations"] += a in seen
            state = a
            seen.add(a)
        c["reactivated_rounds"] += len(seen) > 1
    c["replace_net"] = c["net"] - 2 * c["reactivations"]
    return c


def score(g, records, rng):
    rows = g["rows"]
    h = []
    m = len(rows)
    state = 1
    chosen = [x["action"] for x in records]
    q = [x["quote"] for x in records]
    mask = [x["buy"] for x in q]
    blind = [x["first_action"] for x in q]
    informed = [
        x["second_positive" if s["second"] == 1 else "second_negative"]
        for s, x in zip(rows, q)
    ]
    scores = {}
    static = defaultdict(list)
    for s in rows:
        h.append(s["first"])
        if len(h) >= 2 and h[-1] == h[-2]:
            state = h[-1]
        for k, a in dict(
            immediate=h[-1],
            detector=state,
            history=vote(h),
            positive=1,
            negative=-1,
            abstain=0,
            confirm=h[-1] if len(h) > 1 and h[-1] == h[-2] else 0,
            ma3=vote(h[-3:]),
            ma5=vote(h[-5:]),
            ma8=vote(h[-8:]),
        ).items():
            static[k].append(a)
    for k, acts in static.items():
        scores[k] = metrics(rows, acts, [False] * m)
    scores["adaptive"] = metrics(rows, chosen, mask)
    scores["never"] = metrics(rows, blind, [False] * m)
    scores["always"] = metrics(rows, informed, [True] * m)
    scores["cheap"] = metrics(
        rows,
        [b if s["price"] == 1 else a for a, b, s in zip(blind, informed, rows)],
        [s["price"] == 1 for s in rows],
    )
    scores["cheap_sensor"] = metrics(
        rows,
        [s["second"] if s["price"] == 1 else s["first"] for s in rows],
        [s["price"] == 1 for s in rows],
    )
    assert chosen == [b if x else a for a, b, x in zip(blind, informed, mask)]
    # Realised price-stratum quotas are retrospective. Integrate the uniform
    # counterfactual as well as drawing one equal-price assignment.
    shuffled = mask[:]
    expected = scores["never"]["net"]
    for price in [1, 3]:
        ix = [i for i, s in enumerate(rows) if s["price"] == price]
        if not ix:
            continue
        opts = [mask[i] for i in ix]
        rng.shuffle(opts)
        for i, b in zip(ix, opts):
            shuffled[i] = b
            expected += (
                sum(opts)
                / len(ix)
                * (
                    value(informed[i], rows[i]["target"])
                    - value(blind[i], rows[i]["target"])
                    - price
                )
            )
    scores["random"] = metrics(
        rows, [b if x else a for a, b, x in zip(blind, informed, shuffled)], shuffled
    )
    assert scores["random"]["spent"] == scores["adaptive"]["spent"]
    scores["random"]["expected_net"] = expected
    return scores


def run(binary, d):
    tr, dev, held = build(31001, 32), build(31002, 16), build(31003, 48)
    ids = [{g["id"].split("/")[0] for g in a} for a in [tr, dev, held]]
    assert len(set.union(*ids)) == sum(map(len, ids))
    req = dict(op="fit", training=tr, check=dev)
    db = Path(d) / "core"
    (fit,) = call(binary, db, [req])
    assert "pin" in fit, str(fit)[:200]
    pin = fit["pin"]
    assert (
        call(binary, db, [dict(op="read", pin=pin)])
        == [fit]
        == call(binary, Path(d) / "replica", [req])
    )
    records = ask(binary, db, pin, held)
    totals = defaultdict(lambda: defaultdict(Counter))
    rng = random.Random(99913)
    pairs = defaultdict(Counter)
    by_owner = defaultdict(Counter)
    for i, g in enumerate(held):
        section = records[i * 18 : i * 18 + 18]
        owner, name = g["id"].split("/")
        scores = score(g, section, rng)
        for k, s in scores.items():
            for part in [
                name,
                "all",
                "shift" if name == "reversed_sensor" else "ordinary",
            ]:
                totals[part][k].update(s)
            if name != "reversed_sensor":
                by_owner[owner][k] += s["net"]
        if name == "persistent":
            prev = records[(i - 1) * 18 : i * 18]
            assert prev[:6] == section[:6] and prev[6]["quote"] == section[6]["quote"]
            key = (
                "identical"
                if held[i - 1]["rows"][6]["second"] == g["rows"][6]["second"]
                else "informative"
            )
            if key == "identical":
                assert prev[6] == section[6]
            for r, t in [(prev[6], 1), (section[6], -1)]:
                pairs[key].update(
                    dict(
                        bought=r["quote"]["buy"],
                        correct=r["action"] == t,
                        wrong=r["action"] == -t,
                        declined=r["action"] == 0,
                        net=value(r["action"], t) - r["charged"],
                    )
                )
    wtl = {
        k: [
            sum(v["adaptive"] > v[k] for v in by_owner.values()),
            sum(v["adaptive"] == v[k] for v in by_owner.values()),
            sum(v["adaptive"] < v[k] for v in by_owner.values()),
        ]
        for k in totals["ordinary"]
    }
    scores = fit.pop("scores")
    return dict(
        fit=fit,
        candidates=len(scores),
        top=max(x[1] for x in scores),
        current_only=scores[0][1],
        paired=pairs,
        owner_wtl=wtl,
        totals=totals,
        warning=records[6]["quote"],
        decision_digest=hashlib.sha256(
            json.dumps(records, sort_keys=True).encode()
        ).hexdigest(),
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        print(json.dumps(run(sys.argv[1], d), indent=2, sort_keys=True))
