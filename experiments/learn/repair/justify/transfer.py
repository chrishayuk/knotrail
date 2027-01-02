"""Same induction and graph reader, separate evidence contracts."""

from study import *
from fractions import Fraction
from collections import defaultdict


def encode(x, y, limit):
    v = sorted(set(t for a in x for t in enumerate(a)))
    ids = {a: i for i, a in enumerate(v)}
    z = mine(
        [([ids[t] for t in enumerate(a)], b) for a, b in zip(x, y, strict=True)],
        len(v),
        limit,
    )
    z["vocabulary"] = v
    for r in z["rules"]:
        r["tests"] = [list(v[j]) for j in r["atoms"]]
    return z


def replay(z, name, scope):
    db = WORK / (name + ".db")
    z.update(
        scope=scope, checker=hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
    )
    pin = call([BIN / "obligations", "catalog", db], z)
    cold = call([BIN / "obligations", "recover", db], {})
    assert pin == cold["pin"]
    for a, b in zip(z["rules"], cold["rules"], strict=True):
        assert all(a[k] == v for k, v in b.items())
    return pin, cold["rules"]


def matches(tests, row):
    return all(row[k] == v for k, v in tests)


def maths():
    data = list(itertools.product(range(-16, 16), repeat=3))
    random.Random(4601).shuffle(data)

    def feat(row):
        return [z for a in row for z in (int(a < 0), abs(a).bit_length())]

    def safe(row, right=True, bits=8):
        a, b, c = row
        m = 2 ** (bits - 1)
        temp = b * c if right else a * b
        return -m <= temp < m and -m <= a * b * c < m

    X = list(map(feat, data))
    old = [safe(x, False) for x in data]
    new = [safe(x) for x in data]
    smaller = [safe(x, True, 7) for x in data]
    z = encode(X[:8192], new[:8192], 16)

    # Independent total assignments on every matching input. No extrapolation.
    def execute(row, right, bits):
        a, b, c = row
        if right:
            a, c = c, a
        mid = a * b
        for v in [mid, mid * c]:
            if v.bit_length() + (v < 0 and (-v) & (-v - 1) == 0) * (-1) >= bits:
                return None
        return mid * c

    for row, x, y, w in zip(data, old, new, smaller):
        for right, bits, ok in [(False, 8, x), (True, 8, y), (True, 7, w)]:
            out = execute(row, right, bits)
            assert (out is not None) == ok and (
                not ok or out == row[0] * row[1] * row[2]
            )
    for r in z["rules"]:
        cases = [i for i, a in enumerate(X) if matches(r["tests"], a)]
        bad = next((i for i in cases if not new[i]), -1)
        r.update(
            counterexample=bad,
            certified=int(bad < 0),
            gains=sum(i < 8192 and not old[i] for i in cases),
        )
    pin, rules = replay(
        z,
        "arithmetic",
        "int8 checked x*(y*z) cube [-16,15]^3 compared with (x*y)*z, seed 4601",
    )

    # Discard search structures and evaluate from the graph on all assignments.
    def evaluate(cert):
        union = set()
        invalid = 0
        for r in rules:
            if cert and not r["certified"]:
                continue
            hits = {i for i, a in enumerate(X) if matches(r["tests"], a)}
            invalid += any(not smaller[i] for i in hits)
            union |= hits
        return dict(
            covered=len(union),
            gains=sum(new[i] and not old[i] for i in union),
            losses=sum(old[i] and not new[i] for i in union),
            failed=sum(not new[i] for i in union),
            invalid_at_seven_bits=invalid,
            invalid_uses=sum(not smaller[i] for i in union),
        )

    report = dict(
        pin=pin,
        source=z["source"],
        layers=z["layers"],
        rules=len(rules),
        certified=sum(r["certified"] for r in rules),
        size=len(data),
        candidate_input_checks=len(data) * len(rules),
        original=sum(old),
        always=sum(new),
        always_gains=sum(b and not a for a, b in zip(old, new)),
        always_losses=sum(a and not b for a, b in zip(old, new)),
        raw=evaluate(False),
        checked=evaluate(True),
    )
    assert report["checked"]["failed"] == 0
    save("maths.json", report)
    return report


def lexical():
    d = Path(os.environ.get("LEX", "/private/tmp/qlm-lex-learn-20261231"))

    def read(n):
        return [json.loads(s) for s in (d / (n + ".jsonl")).read_text().splitlines()]

    fit = read("fit")
    pred = read("predict")
    assert all("gain" not in x for x in pred)
    assert not {x["group"] for x in fit} & {x["group"] for x in pred}
    assert len({(r["pin"], r["permission"]) for r in fit + pred}) == 1

    def feat(r):
        return (int(r["arm"][1:]), *r["attrs"])

    x = list(map(feat, fit))
    z = encode(x, [r["gain"] >= 0 for r in fit], 8)
    for r in z["rules"]:
        cases = [i for i, a in enumerate(x) if matches(r["tests"], a)]
        assert len(cases) == r["support"] and all(fit[i]["gain"] >= 0 for i in cases)
        r.update(
            certified=0, gains=sum(fit[i]["gain"] > 0 for i in cases), counterexample=-1
        )
    pin, rules = replay(
        z,
        "lexical",
        fit[0]["pin"] + "/" + fit[0]["permission"] + " shadow, fit " + digest(fit),
    )

    def value(a):
        return max(
            (
                Fraction(r["gains"], r["support"])
                for r in rules
                if matches(r["tests"], a)
            ),
            default=0,
        )

    scores = list(map(value, map(feat, pred)))
    events = defaultdict(list)
    for i, r in enumerate(pred):
        events[r["event"]].append(i)
    choices = [max(k, key=scores.__getitem__) for k in events.values()]
    used = [i for i in choices if scores[i] > 0]
    gold = read("check")
    assert pred == [{k: v for k, v in r.items() if k != "gain"} for r in gold]
    aliases = defaultdict(set)
    for r in fit + gold:
        aliases[feat(r)].add(r["gain"])
    counts = Counter(gold[i]["gain"] for i in used)
    report = dict(
        source=z["source"],
        pin=pin,
        layers=z["layers"],
        nominations=len(rules),
        supported_gains=sum(r["gains"] > 0 for r in rules),
        ruled_out=sum(
            any(a["gain"] < 0 and matches(r["tests"], feat(a)) for a in gold)
            for r in rules
        ),
        events=len(events),
        used=len(used),
        gains=counts[1],
        losses=counts[-1],
        neutral=counts[0],
        both_signs=sum({1, -1} <= s for s in aliases.values()),
        certified=0,
        decisions=digest(used),
        fit=len(fit),
        offers=len(pred),
    )
    save("lexical.json", report)
    return report


if __name__ == "__main__":
    for f in (maths, lexical):
        print({k: v for k, v in f().items() if k != "layers"})
