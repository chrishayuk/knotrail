"""Only the scorer interprets the environment names. Binary tapes go to the simulator."""

import json, random, sys


def tape(seed, b, shift):
    r = random.Random(seed)
    start, n = (
        [(7, 26), (17, 25), (49, 13)] if shift else [(12, 25), (12, 25), (44, 16)]
    )[b]
    t0 = start + int(r.random() * n)
    return sum(
        1 << t
        for t in range(t0, 64)
        if (b != 1 or (t - t0) % 16 < 8) and r.random() < 0.965
    )


def banks(seed, n, shift):
    return [[tape(seed + 3000 * k + j, k, shift) for j in range(n)] for k in range(3)]


if sys.argv[1] == "panel":
    for i in range(16):
        print(json.dumps(banks(6000000 + i * 10000, 2048, False)))
else:
    for i in range(192):
        print(
            json.dumps(
                [
                    banks(7000000 + i * 50000 + j * 10000, n, (i // 16) % 3 == 1)
                    for j, n in enumerate([128, 128, 512, 512, 512])
                ]
            )
        )
