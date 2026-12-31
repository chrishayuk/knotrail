"""Fit a conjunction on observed paired consequences. Full support is audited separately."""

import itertools, json, random, sys
from collections import Counter
from pathlib import Path

root = Path(__file__).resolve().parent
p = json.loads(Path(root.parent / "invent-control/original.json").read_text())["policy"]
q = json.loads(Path(root.parent / "preserve/evidence/report.json").read_text())[
    "beneficial"
][0]["q"]
assert q[:3] == p[:3] and all(a <= b for a, b in zip(p, q))
banks = [(12, 25, False), (12, 25, True), (44, 16, False)]


def price(x):
    return x[2] - x[3]


def outcomes(bits, mode):
    i = mask = audits = pay = 0
    active = False
    third = -1
    feature = None
    visits = []
    leaf = None
    for t, bit in enumerate(bits):
        probe = False
        if i < 3 and t == p[i]:
            probe = True
            i = 2 * i + 1 + bit
            if i >= 3:
                leaf = i
        elif leaf is not None and t >= p[leaf]:
            diverge = q[leaf] != p[leaf]
            extra = mode.endswith("extra")
            if diverge and t == (q[leaf] if extra else p[leaf]):
                feature = (
                    (leaf - 3) // 2,
                    (leaf - 3) % 2,
                    int(active),
                    mask & 1,
                    mask >> 1,
                )
                if extra:
                    feature += (third,)
            if t == p[leaf] and (mode != "new" or not diverge):
                third = bit
                probe = True
            if t == q[leaf] and diverge and mode in ("new", "extra"):
                probe = True
        if probe:
            active = bit
            audits += 1
            visits.append(t)
        elif active:
            active = bit
            if bit:
                mask |= 1 << (t % 2)
            pay += 4 if bit else -8
    return feature, (int(mask != 0), int(mask == 3), pay, audits), visits


def tapes():
    rng = random.Random(440018)
    for b, (low, n, cyc) in enumerate(banks):
        for _ in range(1024):
            onset = rng.randrange(low, low + n)
            yield b, [
                int(
                    t >= onset
                    and (not cyc or (t - onset) % 16 < 8)
                    and rng.randrange(200) < 193
                )
                for t in range(64)
            ]


def match(feat, clause):
    return feat is not None and all(
        v < 0 or v == a for v, a in zip(clause, feat, strict=True)
    )


def train():
    rules = {}
    for mode in ["new", "extra"]:
        cells = Counter()
        for b, bits in tapes():
            _, x, _ = outcomes(bits, "base")
            feat, y, _ = outcomes(bits, mode)
            if feat is not None:
                cells[
                    (
                        feat,
                        b < 2 and (x[0] > y[0] or x[1] > y[1]),
                        (y[1] - x[1]) if b == 2 else 0,
                        price(y) - price(x),
                    )
                ] += 1
        best = (0, 0, 0)
        winner = None
        attempts = 0
        for clause in itertools.product([-1, 0, 1], repeat=5 + (mode == "extra")):
            attempts += 1
            loss = gain = utility = 0
            for (f, l, g, u), n in cells.items():
                if match(f, clause):
                    loss += n * l
                    gain += n * g
                    utility += n * u
            score = (gain, utility, -sum(v >= 0 for v in clause))
            if not loss and score > best:
                best = score
                winner = clause
        rules[mode] = dict(clause=winner, rank=best, tries=attempts)
    return rules


if __name__ == "__main__":
    print(json.dumps(train(), indent=2))
