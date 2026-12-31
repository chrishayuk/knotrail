"""Export inspectable evidence. Generate larger witnesses from legal histories."""

from pathlib import Path
import json, random, sys, os

P = Path(os.environ["REP"]) / "experiments/learn/repair/represent"
sys.path.insert(0, str(P))
import verify

rules = json.loads((P / "results/concordance.json").read_text())


def match(board, k):
    seen = {
        (x - k, y - len(board[k]), v)
        for x, c in enumerate(board)
        for y, v in enumerate(c)
    }
    return [r["n"] for r in rules if all(tuple(t) in seen for t in r["tests"])]


def find(w, h):
    rng = random.Random(1230 + w)
    saved = {}
    for _ in range(5000):
        cols = [[] for x in range(w)]
        pieces = [set(), set()]
        path = ""
        for i in range(w * h):
            if i % 2 == 0:
                for k, c in enumerate(cols):
                    if len(c) >= h:
                        continue
                    matches = match(cols, k)
                    if len(matches) == 1 and matches[0] not in saved:
                        assert verify.line(pieces[0] | {(k, len(c))})
                        saved[matches[0]] = dict(path=path, x=k, y=len(c))
                        if len(saved) == 13:
                            return saved
            possible = [
                x
                for x, c in enumerate(cols)
                if len(c) < h and not verify.line(pieces[i % 2] | {(x, len(c))})
            ]
            if not possible:
                break
            x = rng.choice(possible)
            path += str(x)
            pieces[i % 2].add((x, len(cols[x])))
            cols[x].append(1 + i % 2)
    raise AssertionError


larger = [find(*s) for s in [(8, 7), (9, 6)]]
for r in rules:
    r["larger"] = [b[r["n"]] for b in larger]
    for i, c in enumerate([*r["cases"], r["witness"]]):
        b = [[] for _ in range(7)]
        for j, x in enumerate(c["path"]):
            b[int(x)].append(1 + j % 2)
        xx, yy = c["x"], c["y"]
        assert len(b[xx]) == yy
        assert (r["n"] in match(b, xx)) if i == 3 else (not match(b, xx))
        if i < 3:
            assert [
                j
                for j, (dx, dy, v) in enumerate(r["tests"])
                if not (
                    0 <= xx + dx < 7
                    and 0 <= yy + dy < len(b[xx + dx])
                    and b[xx + dx][yy + dy] == v
                )
            ] == [i]
print(
    json.dumps(
        dict(
            pin=json.loads((P / "results/checks.json").read_text())["deep"]["pin"],
            rules=rules,
        ),
        separators=(",", ":"),
    )
)
