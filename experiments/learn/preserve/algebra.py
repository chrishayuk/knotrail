import json, sys, time
from pathlib import Path
from check import verify
from search import discover


def example(x, y):
    z = ("*", x, x)
    u = ("*", x, z)
    v = ("*", y, ("*", y, y))
    return ("+", ("+", ("*", z, z), ("*", z, y)), v), (
        "+",
        v,
        ("*", x, ("+", ("*", x, y), u)),
    )


def cost(t):
    return 0 if isinstance(t, str) else 1 + cost(t[1]) + cost(t[2])


def run(d, stage):
    pair = example("x", "y")
    if stage == "fit":
        trace, attempts, states = discover(*pair, 100000)
        assert verify(*pair, trace)
        (d / "proof.json").write_text(json.dumps(trace, indent=2) + "\n")
        print(dict(attempts=attempts, states=states, length=len(trace)))
        return
    trace = json.load(open(d / "cold.json"))["steps"]
    assert trace == json.load(open(d / "proof.json")) and verify(*pair, trace)
    assert not verify(*pair, trace, "checked-i8")
    assert not verify(*pair, trace, "fuel-limited")
    rejected = 0
    for i in range(len(trace)):
        assert not verify(*pair, trace[:i] + trace[i + 1 :])
        rejected += 1
    # Both small and shape-changing substitutions, including shared variables.
    terms = [
        "w",
        "z",
        ("+", "u", "v"),
        ("*", "u", "v"),
        ("+", ("*", "w", "w"), "u"),
        ("*", ("+", "v", "z"), "w"),
    ]
    count = 0
    for x in terms:
        for y in terms:
            a, b = example(x, y)
            assert verify(a, b, trace)
            assert not verify(
                a, ("+", b[1], ("*", x, ("+", ("*", x, "fresh"), b[2][2][2]))), trace
            )
            count += 1
    # Counterexample to transferring an unbounded integer proof to a finite interpreter.
    assert not verify(*pair, trace, "checked-i16")

    def calc(t, x, y, limit):
        if isinstance(t, str):
            return {"x": x, "y": y}[t]
        a, b = calc(t[1], x, y, limit), calc(t[2], x, y, limit)
        ans = a + b if t[0] == "+" else a * b
        if not -limit <= ans < limit:
            raise OverflowError()
        return ans

    def evaluate(t, x, y, limit):
        try:
            return calc(t, x, y, limit)
        except OverflowError:
            return None

    def scan(limit, n):
        w = []
        for x in range(-n, n + 1):
            for y in range(-n, n + 1):
                a, b = [evaluate(t, x, y, limit) for t in pair]
                if a != b:
                    w.append([x, y, a, b])
        return w

    early = scan(128, 8)
    w = scan(32768, 32)
    assert [-14, -32, None, -624] in w
    # Equal grammar search on renamed terms, plus family with additional input structure.
    fresh = []
    for x, y in [("w", "z"), (terms[2], "z"), ("z", terms[3])]:
        a, b = example(x, y)
        p, k, n = discover(a, b, 100000)
        assert p is None or verify(a, b, p)
        fresh.append(dict(attempts=k, states=n, steps=len(p) if p else None))
    print(
        json.dumps(
            dict(
                fresh=fresh,
                costs=list(map(cost, pair)),
                transfers=count,
                refused=count,
                step_cuts=rejected,
                i8_differences=len(early),
                i16_differences=len(w),
                example=w[0],
            )
        )
    )


if __name__ == "__main__":
    run(Path(sys.argv[1]), sys.argv[2])
