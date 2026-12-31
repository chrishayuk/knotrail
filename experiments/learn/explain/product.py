"""Independent forward product. Each permitted input is shared between the machines."""

import json, sys, os
from fractions import Fraction
from functools import cache
from pathlib import Path
from guard import p, q, banks, outcomes


def event(s, t, v, mode, pattern):
    node, m, a, early = s
    pay = audit = 0
    if node < 3 and t == p[node]:
        return (2 * node + 1 + v, m, v, -1), 0, 1
    if node >= 3:
        x = p[node]
        y = q[node]
        info = ((node - 3) // 2, (node - 3) % 2, a, m & 1, m >> 1, early)
        use = pattern is not None and all(
            u == -1 or u == info[k] for k, u in enumerate(pattern)
        )
        if t == x:
            if mode == "switch" and y != x and use:
                early = 2
            else:
                return (node, m, v, v), 0, 1
        if t == y and x != y and (early == 2 or (mode == "extend" and use)):
            return (node, m, v, early), 0, 1
    if isinstance(mode, int) and t == mode and (pattern is None or not a):
        return (node, m, v, early), 0, 1
    if a:
        pay = 4 if v else -8
        a = v
        if v:
            m |= 1 << (t % 2)
    return (node, m, a, early), pay, audit


@cache
def step(left, right, t, v, mode, pat):
    x, _, _ = event(left, t, v, "base", None)
    y, u, z = event(right, t, v, mode, pat)
    return (x, y), u, z


def exact(b, mode, pat):
    low, n, cyc = banks[b]
    denom = 200**64 * n
    gain = loss = up = down = pay = checks = child = restore = 0
    example = None
    for start in range(low, low + n):
        table = {((0, 0, 0, -1),) * 2: (1, 0)}
        revenue = cost = 0
        for t in range(64):
            free = t >= start and (not cyc or (t - start) % 16 < 8)
            new = {}
            cost *= 200
            revenue *= 200
            for (i, j), (w, tape) in table.items():
                for v, mass in [(0, 7), (1, 193)] if free else [(0, 200)]:
                    nxt, u, c = step(i, j, t, v, mode, pat)
                    weight = w * mass
                    revenue += u * weight
                    cost += c * weight
                    prior, hist = new.get(nxt, (0, tape | (v << t)))
                    new[nxt] = (prior + weight, hist)
            table = new
        assert sum(v[0] for v in table.values()) == 200**64
        pay += revenue
        checks += cost
        for (i, j), (w, bits) in table.items():
            a = i[1]
            c = j[1]
            loss += w * int(a != 0 and c == 0)
            gain += w * int(a == 0 and c != 0)
            down += w * int(a == 3 and c != 3)
            up += w * int(a != 3 and c == 3)
            child += w * int(c == 3)
            restore += w * int(c != 0)
            if (a and not c or a == 3 and c != 3) and example is None:
                example = dict(
                    start=start, ones=[k for k in range(64) if bits >> k & 1]
                )
    return dict(
        safe=loss == down == 0,
        loss=loss / denom,
        gain=gain / denom,
        child_loss=down / denom,
        child_gain=up / denom,
        child=child / denom,
        recovery=restore / denom,
        net=(pay - checks) / denom,
        audits=checks / denom,
        loss_witness=example,
    )


def run():
    fit = json.loads(Path(sys.argv[1]).read_text())
    actions = {
        "original": ("base", None),
        "proposal": ("switch", ()),
        "chosen3": ("switch", tuple(fit["new"]["clause"])),
        "double": ("extend", ()),
        "weak3": ("extend", (-1, -1, -1, -1, -1, 0)),
        "incomplete": ("extend", (-1, -1, -1, 0, -1, -1)),
        "chosen4": ("extend", tuple(fit["extra"]["clause"])),
    }
    result = {}
    for name, (m, patt) in actions.items():
        z = [exact(b, m, patt) for b in range(3)]
        result[name] = dict(
            banks=z,
            individual=all(v["safe"] for v in z[:2]),
            late=z[-1]["child"],
            paid=sum(v["audits"] for v in z),
            net=sum(v["net"] for v in z),
        )
    # Stronger post hoc ceiling, a fourth fixed clock strictly after all incumbent audits.
    later = {}
    for channel, rule in [("constant", None), ("only_inactive", ())]:
        later[channel] = []
        for t in range(max(p) + 1, 64):
            z = [exact(b, t, rule) for b in range(3)]
            later[channel].append(
                dict(
                    t=t,
                    individual=all(v["safe"] for v in z[:2]),
                    late=z[-1]["child"],
                    paid=sum(v["audits"] for v in z),
                    net=sum(v["net"] for v in z),
                )
            )
    # The original rational marginal solver is used only after selection.
    prev = Path(__file__).resolve().parents[1] / "invent-control"
    sys.path.insert(0, str(prev))
    os.chdir(prev)
    import oracle

    for j, (lo, n, c) in enumerate(banks):
        for k, (u, r, a) in zip(
            ["original", "proposal"], oracle.family([tuple(p), tuple(q)], lo, n, c)
        ):
            x = result[k]["banks"][j]
            assert (x["net"], x["recovery"], x["child"]) == tuple(map(float, [u, r, a]))
    # Two histories are identical on every observation the existing policy can
    # make before it must choose an early or late final check.
    pair = []
    for onset in [36, 52]:
        bits = [int(onset <= t <= onset + 2) for t in range(64)]
        a, x, c = outcomes(bits, "base")
        b, y, d = outcomes(bits, "new")
        _, z, h = outcomes(bits, "extra")
        pair.append(
            dict(
                onset=onset,
                observable=b,
                payments=[c, d, h],
                children=[x[1], y[1], z[1]],
            )
        )
    assert pair[0]["observable"] == pair[1]["observable"] and [
        z["children"] for z in pair
    ] == [[1, 0, 1], [0, 1, 1]]
    print(json.dumps(dict(pair=pair, arms=result, fixed_later=later), indent=2))


if __name__ == "__main__":
    run()
