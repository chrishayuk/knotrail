"""Sufficient, conservative, offline. No access to the search procedure."""


def line(points):
    for x, y in points:
        for a, b in [(1, 0), (0, 1), (1, 1), (1, -1)]:
            if all((x + a * i, y + b * i) in points for i in (1, 2, 3)):
                return True
    return False


def win(facts, k, h, side=1):
    return line({(x, y) for x, y, z in facts if z == side} | {(k, h)})


def image(v, op, k, h):
    if op["op"] == "Read":
        return v
    a = [k, h][op["arg"]]
    return {"Multiply": v * a, "Add": v + a, "Subtract": v - a}[op["op"]]


def certify(plan, clauses, width, height):
    if any(op["arg"] > 1 for op in plan):
        return []
    contexts = []
    for k in range(width):
        for h in range(height):
            table = {}
            for x in range(width):
                for y in range(height):
                    if x == k and y >= h:
                        continue
                    pair = image(x, plan[0], k, h), image(y, plan[1], k, h)
                    table.setdefault(pair, []).append((x, y))
            contexts.append((k, h, table))

    def sufficient(r):
        possible = 0
        for k, h, mapping in contexts:
            terms = [(mapping.get((a, b), []), c) for a, b, c in r["tests"]]
            if any(not p for p, c in terms):
                continue
            possible += 1
            forced = {p[0] for p, c in terms if c == 1 and len(p) == 1}
            if line(forced) or not line(forced | {(k, h)}):
                return False
        return possible > 0

    return [i for i, r in enumerate(clauses) if sufficient(r)]
