"""Reasoning controls. Count failing proposals as well as accepted ones."""

from lemma import *
import time
from collections import Counter
from algebra import cost


def normal(t):
    if type(t) == str:
        return Counter({(t,): 1})
    l, r = normal(t[1]), normal(t[2])
    if t[0] == "+":
        return l + r
    a = Counter()
    for x, i in l.items():
        for y, j in r.items():
            a[tuple(sorted(x + y))] += i * j
    return a


def bi(l, r, limit):
    # Match common context first. Search the smaller frontier at each layer.
    if l == r:
        return [], 0
    if type(l) == type(r) == tuple and l[0] == r[0]:
        a, i = bi(l[1], r[1], limit // 2)
        if a is not None:
            b, j = bi(l[2], r[2], limit - i)
            if b is not None:
                return at(a, [0]) + at(b, [1]), i + j
        else:
            j = 0
    else:
        i = j = 0
    seen = [{l: []}, {r: []}]
    layer = [[l], [r]]
    n = i + j
    while all(layer):
        k = int(len(layer[1]) < len(layer[0]))
        tmp = []
        for x in layer[k]:
            for op, path, y in moves(x):
                if n >= limit:
                    return None, n
                n += 1
                if y in seen[k]:
                    continue
                seen[k][y] = seen[k][x] + [dict(rule=op, path=list(path))]
                if y in seen[1 - k]:
                    rev = [
                        dict(rule=[0, 2, 1, 4, 3][s["rule"]], path=s["path"])
                        for s in seen[1][y][::-1]
                    ]
                    return seen[0][y] + rev, n
                tmp.append(y)
        layer[k] = tmp
    return None, n


def ordered(l, r, law, cap):
    # Remember the exact address sequence but no variable schema.
    queue = [(l, [])]
    seen = {l}
    n = 0
    for t, tr in queue:
        if t == r:
            return tr, n
        for p, _ in sites(t):
            if n == cap:
                return None, n
            n += 1
            seq = at(law["steps"], p)
            try:
                nxt = apply(t, seq)
            except ValueError:
                continue
            if nxt not in seen:
                seen.add(nxt)
                queue.append((nxt, tr + seq))
    return None, n


def tasks(law):
    l, r = map(freeze, [law["left"], law["right"]])
    v = sorted(set(leaves(l)))
    terms = [
        "w",
        "z",
        ("+", "j", "k"),
        ("*", "p", "q"),
        ("+", ("*", "m", "n"), "i"),
        ("*", "u", ("+", "v", "w")),
    ]
    for i, x in enumerate(terms):
        for k in range(4):
            e = dict(zip(v, [x, terms[(i + 1) % 6], terms[(i + k + 2) % 6], "z"]))
            a, b = subst(l, e), subst(r, e)
            if k == 1:
                a, b = ("*", "v", a), ("*", "v", b)
            if k == 2:
                a, b = ("+", a, ("+", "w", a)), ("+", b, ("+", "w", b))
            if k == 3:
                e2 = dict(zip(v, ["m", "n", "t", x]))
                a, b = ("*", a, subst(l, e2)), ("*", b, subst(r, e2))
            yield a, b


def run(d):
    law = json.loads(Path(d / "first.json").read_text())
    second = json.loads(Path(d / "second.json").read_text())
    pairs = list(tasks(law))
    assert len(set(pairs)) == 24
    limit = 10000

    def macro(l, r):
        plan = derive(l, r, law, limit)
        return plan["steps"], plan["tests"]

    z = {}
    for name, solver in [
        ("bfs", lambda a, b: discover(a, b, limit)[:2]),
        ("bidirectional", lambda a, b: bi(a, b, limit)),
        ("sequence", lambda a, b: ordered(a, b, law, limit)),
        ("lemma", macro),
    ]:
        count = Counter()
        t = time.process_time_ns()
        for a, b in pairs:
            tr, n = solver(a, b)
            count["attempts"] += n
            if tr is None:
                count["unresolved"] += 1
                continue
            assert verify(a, b, tr)
            count["verified"] += 1
            count["steps"] += len(tr)
        count["cpu_ns"] = time.process_time_ns() - t
        z[name] = count
    t = time.process_time_ns()
    for a, b in pairs:
        assert normal(a) == normal(b)
    z["normal"] = dict(equal=len(pairs), cpu_ns=time.process_time_ns() - t)
    # Requalify the inverse proof under a shared execution budget.
    a, b = freeze(second["left"]), freeze(second["right"])
    reverse = [
        dict(rule=[0, 2, 1, 4, 3][s["rule"]], path=s["path"])
        for s in second["steps"][::-1]
    ]
    assert verify(b, a, reverse)
    variants = [b, ("+", b[1], a[2]), ("+", a[1], b[2]), a]
    fuel = [cost(x) for x in variants]
    assert fuel == [9, 10, 10, 11] and all(normal(x) == normal(a) for x in variants)
    z["calls"] = fuel
    left, right = freeze(law["left"]), freeze(law["right"])

    # Signed execution challenge. Evaluate the same trace under explicit 8-bit checks.
    def run8(t, env):
        if type(t) == str:
            return env[t]
        x, y = run8(t[1], env), run8(t[2], env)
        n = x + y if t[0] == "+" else x * y
        if not -128 <= n < 128:
            raise OverflowError
        return n

    def test(t, env):
        try:
            return run8(t, env)
        except OverflowError:
            return None

    failures = []
    for vs in itertools.product([-16, -8, -4, -1, 0, 1, 4, 8, 16], repeat=4):
        env = dict(zip(sorted(set(leaves(left))), vs))
        x, y = test(left, env), test(right, env)
        if x != y:
            failures.append((env, x, y))
    assert failures and not verify(left, right, law["steps"], "checked-i8")
    z["checked8"] = dict(cases=9**4, differences=len(failures), example=failures[0])
    z["negative"] = 0
    for a, b in pairs:
        wrong = ("+", b, "fresh")
        assert normal(a) != normal(wrong) and derive(a, wrong, law, limit) is None
        z["negative"] += 1
    print(json.dumps(z, indent=2))


if __name__ == "__main__":
    run(Path(sys.argv[1]))
