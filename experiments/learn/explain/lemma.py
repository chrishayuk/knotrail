"""Induce rewrite schemas from common subpaths. The prior checker is immutable."""

from pathlib import Path
import json, itertools, sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "preserve"))
from search import discover, moves
from check import verify, rewrite, match, subst
from algebra import example


def node(t, p):
    for k in p:
        t = t[1 + k]
    return t


def plug(t, p, r):
    if not p:
        return r
    a = list(t)
    a[p[0] + 1] = plug(a[p[0] + 1], p[1:], r)
    return tuple(a)


def freeze(t):
    return tuple(map(freeze, t)) if type(t) == list else t


def at(steps, prefix):
    return [dict(rule=r["rule"], path=list(prefix) + r["path"]) for r in steps]


def apply(t, steps):
    for s in steps:
        t = rewrite(t, s["rule"], s["path"])
    return t


def leaves(t):
    if type(t) == str:
        return [t]
    return leaves(t[1]) + leaves(t[2])


def windows(t, trace):
    out = {}
    for i, s in enumerate(trace):
        prefix = s["path"]
        for j in range(i, len(trace)):
            p = trace[j]["path"]
            while p[: len(prefix)] != prefix:
                prefix = prefix[:-1]
            if j == i:
                continue
            key = tuple(
                (r["rule"], tuple(r["path"][len(prefix) :])) for r in trace[i : j + 1]
            )
            out[key] = node(t, prefix)
        t = apply(t, [s])
    return out


def generalize(a, b, env):
    if type(a) == type(b) == tuple and a[0] == b[0]:
        return (a[0], generalize(a[1], b[1], env), generalize(a[2], b[2], env))
    return env.setdefault((a, b), "v" + str(len(env)))


def value(t, x):
    if type(t) == str:
        return x[t]
    a, b = value(t[1], x), value(t[2], x)
    return a + b if t[0] == "+" else a * b


def refine(left, right, proof):
    # Initially give each occurrence its own variable. Test which observed
    # equalities are needed by the path. Refit the guard with the fewest.
    names = leaves(left)
    pairs = [
        (i, j) for j in range(len(names)) for i in range(j) if names[i] == names[j]
    ]
    rejects = []

    def fresh(t, it):
        if type(t) == str:
            return next(it)
        return t[0], fresh(t[1], it), fresh(t[2], it)

    for n in range(len(pairs) + 1):
        for eq in itertools.combinations(pairs, n):
            xs = ["r" + str(i) for i in range(len(names))]
            for i, j in eq:
                xs[j] = xs[i]
            a = fresh(left, iter(xs))
            b = subst(right, {name: xs[names.index(name)] for name in names})
            if verify(a, b, proof):
                return a, b, list(eq), rejects
            keys = sorted(set(xs))
            for args in itertools.product(range(3), repeat=len(keys)):
                e = dict(zip(keys, args))
                if value(a, e) != value(b, e):
                    rejects.append(
                        dict(
                            eq=eq,
                            inputs=[e[k] for k in xs],
                            values=[value(a, e), value(b, e)],
                        )
                    )
                    break
            else:
                raise ValueError("unresolved")
    raise ValueError("no proof")


def train():
    a, b = example("x", "y")
    prior = json.loads(
        Path(
            Path(__file__).resolve().parents[1] / "preserve/evidence/proof.json"
        ).read_text()
    )
    assert verify(a, b, prior)
    k = ("*", "i", "j")
    c = ("+", ("*", k, "m"), ("*", k, "n"))
    d = ("*", "i", ("+", ("*", "j", "n"), ("*", "j", "m")))
    steps, tries, states = discover(c, d, 100000)
    assert verify(c, d, steps)
    first = windows(a, prior)
    second = windows(c, steps)
    common = sorted(first.keys() & second.keys(), key=lambda t: (-len(t), t))
    key = common[0]
    trace = [dict(rule=i, path=list(p)) for i, p in key]
    env = {}
    l = generalize(first[key], second[key], env)
    r = generalize(apply(first[key], trace), apply(second[key], trace), env)
    left, right, eq, rejected = refine(l, r, trace)
    assert verify(left, right, trace)
    return dict(
        left=left,
        right=right,
        steps=trace,
        eq=eq,
        rejected=rejected,
        common=len(common),
        tries=tries,
        states=states,
    )


def sites(t):
    if type(t) == tuple:
        yield [], t
        for i in (0, 1):
            for p, x in sites(t[1 + i]):
                yield [i] + p, x


def derive(left, right, law, limit):
    # Breadth-first over applications of a learned lemma, with its proof checked
    # under each substitution and under the final enclosing expression.
    ll, rr = freeze(law["left"]), freeze(law["right"])
    assert verify(ll, rr, law["steps"])
    queue = [(left, [], [])]
    seen = {left}
    tests = 0
    for current, addresses, trace in queue:
        if current == right:
            assert verify(left, right, trace)
            return dict(paths=addresses, steps=trace, tests=tests)
        for path, t in sites(current):
            tests += 1
            if tests > limit:
                return None
            env = {}
            if not match(ll, t, env):
                continue
            nxt = plug(current, path, subst(rr, env))
            if nxt in seen:
                continue
            proof = at(law["steps"], path)
            assert verify(current, nxt, proof)
            seen.add(nxt)
            queue.append((nxt, addresses + [path], trace + proof))
    return None


def stage2(law):
    x, y = law["left"], law["right"]
    # The target is provided. The search must discover where to use generation one.
    l, r = freeze(x), freeze(y)
    mapping = {n: "p" + str(i) for i, n in enumerate(sorted(set(leaves(l))))}
    a, b = ("+", l, subst(l, mapping)), ("+", r, subst(r, mapping))
    return dict(left=a, right=b, **derive(a, b, law, 200))


if __name__ == "__main__":
    print(json.dumps(train(), indent=2))
