"""Fixed external Connect Four verifier. No induction imports."""


def wins(points, length=4):
    return any(
        all((x + k * dx, y + k * dy) in points for k in range(1, length))
        for x, y in points
        for dx, dy in [(1, 0), (1, 1), (1, -1), (0, 1)]
    )


def certificate(conditions, length=4):
    # Sufficient for every legal placement meeting this conjunction.
    mine = {(x, y) for x, y, z in conditions if z == 1}
    return not wins(mine, length) and wins(mine | {(0, 0)}, length)


def child_outcome(b, m, n=36):
    who = 1 + n % 2
    b[m].append(who)
    x = m
    y = len(b[m]) - 1
    for dx, dy in [(1, 0), (1, 1), (1, -1), (0, 1)]:
        total = 1
        for sign in (-1, 1):
            k, j = x + sign * dx, y + sign * dy
            while 0 <= k < 7 and 0 <= j < len(b[k]) and b[k][j] == who:
                total += 1
                k += sign * dx
                j += sign * dy
        if total >= 4:
            b[m].pop()
            return 1
    if n == 41:
        r = 0
    else:
        legal = [k for k in (3, 2, 4, 1, 5, 0, 6) if len(b[k]) < 6]
        r = -max(child_outcome(b, k, n + 1) for k in (legal[:1] if n % 2 else legal))
    b[m].pop()
    return r
