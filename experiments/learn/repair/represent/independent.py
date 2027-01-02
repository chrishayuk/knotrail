"""Challenge only. No refitting from game scores."""

from evaluate import *
from collections import Counter


def wider(w, h, seed, n=512):
    rng = random.Random(seed)
    seen = set()
    rows = []
    expected = []
    while len(seen) < n:
        cols = [[] for _ in range(w)]
        target = 2 * rng.randrange(4, (w * h - 4) // 2)
        ps = [set(), set()]
        for j in range(target):
            opts = [k for k in range(w) if len(cols[k]) < h]
            rng.shuffle(opts)
            for k in opts:
                t = (k, len(cols[k]))
                if not verify.line(ps[j % 2] | {t}):
                    ps[j % 2].add(t)
                    cols[k].append(1 + j % 2)
                    break
            else:
                break
        if sum(map(len, cols)) < target:
            continue
        ident = min(str(cols), str(cols[::-1]))
        if ident in seen:
            continue
        seen.add(ident)
        facts = [[x, y, v] for x, c in enumerate(cols) for y, v in enumerate(c)]
        for k in range(w):
            if len(cols[k]) < h:
                rows.append(dict(facts=facts, key=k))
                expected.append(verify.win(facts, k, len(cols[k])))
    return dict(
        roots=n, offers=len(rows), positives=sum(expected), scores=audit(rows, expected)
    )


def audit(rows, y):
    out = {}
    for name, z in load("checks").items():
        if name == "scramble":
            continue
        a, c = predict(name, z["pin"], rows)
        assert all(not x or b for x, b in zip(a, y, strict=True))
        out[name] = dict(found=sum(a), missed=sum(y) - sum(a), tests=c)
    return out


def defence(roots):
    z = load("deep_graph")
    grants = load("checks")["deep"]
    rules = [z["rules"][i]["tests"] for i in grants["accepted"]]
    assert z["plan"] == [dict(op="Subtract", arg=0), dict(op="Subtract", arg=1)]

    # Static predicate evaluated on the current board. A prospective blocker is
    # never an enemy piece. Only the height at its own column can increase.
    def enemy(cols, k, dy):
        h = len(cols[k]) + dy
        return h < 6 and any(
            all(
                0 <= k + x < 7
                and 0 <= h + y < len(cols[k + x])
                and cols[k + x][h + y] == 2
                for x, y, _ in t
            )
            for t in rules
        )

    count = Counter()
    inputs = []
    answers = []
    for p, s in roots:
        b = board(p)
        moves = [k for k in order if s[k] != -2]
        free = not any(verify.win(sample(p, k)["facts"], k, len(b[k])) for k in moves)
        now = {j for j in moves if enemy(b, j, 0)}
        for j in moves:
            o = sample(p, j)
            inputs.append(
                dict(key=j, facts=[[x, y, 3 - owner] for x, y, owner in o["facts"]])
            )
            answers.append(verify.win(o["facts"], j, len(b[j]), 2))
        if not free:
            continue
        count["nonwinning"] += 1
        safe = [k for k in moves if not (now - {k}) and not enemy(b, k, 1)]
        actual = []
        for k in moves:
            after = [c[:] for c in b]
            after[k].append(1)
            occupied = {
                (x, y) for x, c in enumerate(after) for y, u in enumerate(c) if u == 2
            }
            if not any(
                verify.line(occupied | {(j, len(c))})
                for j, c in enumerate(after)
                if len(c) < 6
            ):
                actual.append(k)
        assert actual == safe
        count["checked"] += len(moves)
        count["safe"] += len(safe)
        count["unique"] += len(safe) == 1
        count["none"] += not safe
        count["double"] += len(now) > 1
        count["unique_guarantees_win"] += len(safe) == 1 and s[safe[0]] == 1
    r, c = predict("deep", grants["pin"], inputs)
    assert r == answers
    return dict(**count, opponent_actions=len(r), opponent_threats=sum(r), tests=c)


def symmetry():
    z = load("deep_graph")
    bank = {
        frozenset((x, y) for x, y, v in z["rules"][i]["tests"])
        for i in load("checks")["deep"]["accepted"]
    }
    matches = {}
    for name, f in [
        ("mirror", lambda x, y: (-x, y)),
        ("turn90", lambda x, y: (y, -x)),
        ("turn180", lambda x, y: (-x, -y)),
        ("vertical_flip", lambda x, y: (x, -y)),
    ]:
        matches[name] = sum(frozenset(f(*p) for p in terms) in bank for terms in bank)
    return matches


def run():
    lines = (WORK / "roots.txt").read_text().splitlines()
    new = list(map(unpack, lines[12288:]))
    assert len(new) == 2048
    d = dict(
        new=held(new),
        prior=held(list(map(unpack, lines[10240:12288]))),
        defence=defence(new),
        symmetry=symmetry(),
        wide=wider(8, 7, 6048),
        long=wider(9, 6, 6096),
    )
    save("evaluation.json", d)
    return d
