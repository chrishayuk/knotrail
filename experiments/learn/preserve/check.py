"""Trusted rule kernel. No fit, scoring, sampling or search imports."""

# A rule schema is a pair of patterns over metavariables.
SCHEMAS = {
    0: [((o, "a", "b"), (o, "b", "a")) for o in "+*"],
    1: [((o, (o, "a", "b"), "c"), (o, "a", (o, "b", "c"))) for o in "+*"],
    3: [(("*", "a", ("+", "b", "c")), ("+", ("*", "a", "b"), ("*", "a", "c")))],
}
for i in (1, 3):
    SCHEMAS[i + 1] = [(r, l) for l, r in SCHEMAS[i]]


def valid(t):
    return (type(t) == str and t.isidentifier()) or (
        type(t) == tuple
        and len(t) == 3
        and t[0] in ("+", "*")
        and valid(t[1])
        and valid(t[2])
    )


def match(pattern, t, env):
    if type(pattern) == str:
        return env.setdefault(pattern, t) == t
    return (
        type(t) == tuple
        and pattern[0] == t[0]
        and all(match(pattern[i], t[i], env) for i in (1, 2))
    )


def subst(t, env):
    if type(t) == str:
        return env[t]
    return t[0], subst(t[1], env), subst(t[2], env)


def rewrite(t, r, path):
    if path:
        if type(t) != tuple or type(path[0]) != int or path[0] not in (0, 1):
            raise ValueError("invalid address")
        n = list(t)
        i = 1 + path[0]
        n[i] = rewrite(n[i], r, path[1:])
        return tuple(n)
    for a, b in SCHEMAS[r]:
        env = {}
        if match(a, t, env):
            return subst(b, env)
    raise ValueError("inapplicable rule")


def verify(left, right, proof, semantics="integer-ring"):
    if (
        semantics != "integer-ring"
        or not valid(left)
        or not valid(right)
        or type(proof) != list
        or len(proof) > 32
    ):
        return False
    try:
        for step in proof:
            if (
                set(step) != {"path", "rule"}
                or type(step["path"]) != list
                or len(step["path"]) > 48
                or type(step["rule"]) != int
            ):
                return False
            left = rewrite(left, step["rule"], step["path"])
        return left == right
    except (KeyError, TypeError, ValueError):
        return False
