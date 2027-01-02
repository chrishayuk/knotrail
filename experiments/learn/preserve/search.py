"""Bounded, unweighted search. Supplied operators and structural rules only."""

from collections import deque


def moves(t):
    if not isinstance(t, tuple):
        return
    op, x, y = t
    yield 0, (), (op, y, x)
    if isinstance(x, tuple) and x[0] == op:
        yield 1, (), (op, x[1], (op, x[2], y))
    if isinstance(y, tuple) and y[0] == op:
        yield 2, (), (op, (op, x, y[1]), y[2])
    if op == "*" and isinstance(y, tuple) and y[0] == "+":
        yield 3, (), ("+", ("*", x, y[1]), ("*", x, y[2]))
    if (
        op == "+"
        and isinstance(x, tuple)
        and isinstance(y, tuple)
        and x[0] == y[0] == "*"
        and x[1] == y[1]
    ):
        yield 4, (), ("*", x[1], ("+", x[2], y[2]))
    for i, c in enumerate((x, y)):
        for r, p, n in moves(c):
            yield r, (i,) + p, (op, n, y) if not i else (op, x, n)


def discover(left, right, cap):
    fringe = deque([left])
    prev = {left: None}
    calls = 0
    while fringe:
        root = fringe.popleft()
        if root == right:
            trace = []
            while prev[root]:
                root, rule, path = prev[root]
                trace.append(dict(rule=rule, path=list(path)))
            return trace[::-1], calls, len(prev)
        for rule, path, n in moves(root):
            if calls == cap:
                return None, calls, len(prev)
            calls += 1
            if n not in prev:
                prev[n] = (root, rule, path)
                fringe.append(n)
    return None, calls, len(prev)
