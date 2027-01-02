"""Post hoc transfer. Order a fixed review quota with the other domain's graph."""

from study import *
from harness import fit, evaluate


def run():
    game = json.loads((WORK / "assess.json").read_text())
    arithmetic = call([BIN / "obligations", "recover", WORK / "arithmetic.db"], {})
    ar = json.loads((WORK / "maths.json").read_text())
    gr = json.loads((WORK / "history.json").read_text())
    panels = {
        "game": (game["rules"], 16368, gr["pins"][0]),
        "maths": (arithmetic["rules"], 8192, ar["pin"]),
    }
    out = {}

    def attrs(a, size):
        return [
            [
                len(r["tests"]),
                r["support"].bit_length(),
                (r["support"] * 1024 // size).bit_length(),
            ]
            for r in a
        ]

    for source, target in [("game", "maths"), ("maths", "game")]:
        a, n, pin = panels[source]
        b, m, _ = panels[target]
        # Refusals include unresolved. This predicts a checker pass only.
        model = fit(
            "priority_" + source,
            attrs(a, n),
            [[(0, 0), (1 if r["certified"] else -1, 0)] for r in a],
            [[], [1]],
            [0] * len(a),
            scope=pin,
        )
        v, tests = evaluate(model, attrs(b, m))
        quota = (len(b) + 3) // 4
        ids = range(len(b))

        def review(key):
            choices = sorted(ids, key=key)[:quota]
            return dict(
                passed=sum(int(b[i]["certified"]) for i in choices), selection=choices
            )

        def support(i):
            return -b[i]["support"]

        out[source + "_to_" + target] = dict(
            model=model,
            reads=tests,
            review=quota,
            targets=len(b),
            recommended=sum(bool(x) for x in v),
            learned=review(lambda i: (not v[i], support(i))),
            support=review(support),
            shortest=review(lambda i: (len(b[i]["tests"]), support(i))),
            expected_random=sum(int(r["certified"]) for r in b) * quota / len(b),
        )
    save("transport.json", out)
