from engine import *
import verify
from verifier import child_outcome


def load(name):
    return json.loads((WORK / (name + ".json")).read_text())


def qualify(name, indices, scope):
    z = worker(name, "inspect", {})
    q = dict(
        pin=z["pin"],
        scope=scope,
        checker=hashlib.sha256(Path(verify.__file__).read_bytes()).hexdigest(),
        accepted=indices,
    )
    pin = worker(name, "qualify", q)
    assert worker(name, "inspect", {}) == dict(z, pin=pin)
    stale = subprocess.run(
        [BIN / "addresses", "run", WORK / (name + ".db")],
        input=json.dumps(dict(pin=z["pin"], rows=[])).encode(),
        capture_output=True,
    )
    assert stale.returncode and b"wrong revision" in stale.stderr
    return pin


def predict(name, pin, rows):
    ans = []
    n = 0
    for i in range(0, len(rows), 8192):
        r = worker(name, "run", dict(pin=pin, rows=rows[i : i + 8192]))
        ans.extend(v is not None for v in r["answers"])
        n += r["tests"]
    return ans, n


def qualify_games():
    out = {}
    for name in ("grid", "prefix", "deep", "scramble"):
        z = worker(name, "inspect", {})
        if name == "scramble":
            assert not z["rules"]
        sizes = [(7, 6), (8, 7), (9, 6)]
        accepted = [verify.certify(z["plan"], z["rules"], w, h) for w, h in sizes]
        keep = sorted(set.intersection(*map(set, accepted)))
        pin = qualify(
            name,
            keep,
            "Lab only. P1 legal nonterminal. Gravity. Connect four. 7x6, 8x7, 9x6.",
        )
        out[name] = dict(pin=pin, accepted=keep, independent=accepted)
    save("checks.json", out)


def held(roots):
    z = load("checks")
    measures = load("concordance")
    items = []
    expected = []
    features = []
    xs = []
    for p, s in roots:
        b = board(p)
        features.append(
            [len(c) for c in b] + [u for c in b for u in c + [0] * (6 - len(c))]
        )
        choices = [k for k in order if s[k] != -2]
        xs.append(choices)
        for k in choices:
            o = sample(p, k)
            items.append(o)
            expected.append(verify.win(o["facts"], k, len(b[k])))
            assert s[k] == child_outcome(b, k)
    pin = json.loads((ROOT.parent / "justify/results/assess.json").read_text())[
        "incumbent"
    ]
    import shutil

    if not (WORK / "incumbent.db").exists():
        shutil.copyfile(ARCH / "graphs/incumbent.db", WORK / "incumbent.db")
    base = call([BIN / "strategy", "read", WORK / "incumbent.db", pin], features)[
        "plans"
    ]
    fallback = [
        k if k in valid else valid[0] for (k,), valid in zip(base, xs, strict=True)
    ]
    out = {}

    def assess(name, v, tests):
        assert len(v) == len(items)
        i = wins = plus = minus = swaps = 0
        actions = []
        for (_, s), valid, b in zip(roots, xs, fallback, strict=True):
            m = next((k for j, k in enumerate(valid) if v[i + j]), b)
            i += len(valid)
            wins += s[m] == 1
            plus += s[m] == 1 and s[b] != 1
            minus += s[m] != 1 and s[b] == 1
            swaps += m != b
            actions.append(m)
        out[name] = dict(
            wins=wins,
            gains=plus,
            losses=minus,
            changes=swaps,
            hits=sum(v),
            errors=sum(x != y for x, y in zip(v, expected)),
            tests=tests,
            actions=digest(actions),
        )

    assess("original", [False] * len(items), 0)
    assess("supplied", expected, 0)
    fixed = []
    manual = []
    for o in items:
        key = o["key"]
        h = sum(x == key for x, y, c in o["facts"])
        bank = {(x - key, y - h, z) for x, y, z in o["facts"]}
        matches = [r for r in measures if all(tuple(t) in bank for t in r["tests"])]
        fixed.append(any([key, h] in r["placements"] for r in matches))
        manual.append(bool(matches))
    assess("absolute", fixed, None)
    assess("manual", manual, None)
    for name in z:
        rows = items
        if name == "scramble":
            perm = list(range(42))
            random.Random(3016).shuffle(perm)
            rows = [
                sample(p, k, perm)
                for (p, _), choices in zip(roots, xs)
                for k in choices
            ]
        v, tests = predict(name, z[name]["pin"], rows)
        assert all(not a or b for a, b in zip(v, expected))
        assess(name, v, tests)
    # Secondary audit computed after all selections. No new graph grant.
    grid = worker("grid", "inspect", {})
    rules = [grid["rules"][i]["tests"] for i in z["grid"]["independent"][0]]
    local = []
    for o in items:
        key = o["key"]
        h = sum(x == key for x, y, c in o["facts"])
        actual = {
            (
                verify.image(x, grid["plan"][0], key, h),
                verify.image(y, grid["plan"][1], key, h),
                c,
            )
            for x, y, c in o["facts"]
        }
        local.append(any(all(tuple(t) in actual for t in r) for r in rules))
    assert all(not x or y for x, y in zip(local, expected))
    assess("primary_scope7x6", local, None)
    return dict(roots=len(roots), actions=len(items), scores=out)
