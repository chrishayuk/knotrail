"""Historical trial replay. Only two databases, the binaries and unlabelled paths."""

import sys, json, hashlib, subprocess
from pathlib import Path
import verifier


def read(args, inputs):
    return json.loads(subprocess.check_output(args, input=json.dumps(inputs).encode()))


def replay(bin, db, paths):
    rows = read([bin / "obligations", "read", db / "conditions.db"], {})
    plans = []
    for r in rows:
        assert (
            r["checker"]
            == hashlib.sha256(Path(verifier.__file__).read_bytes()).hexdigest()
        )
        assert r["fallback"] == rows[0]["fallback"]
        assert sorted(r["priority"]) == list(range(7))
        terms = []
        for c in r["conditions"]:
            assert verifier.certificate(c["tests"])
            terms.append(c["tests"])
        plans.append(terms)
    boards = []
    features = []
    for p in paths:
        assert len(p) == 36
        cols = [[] for _ in range(7)]
        for i, m in enumerate(map(int, p)):
            cols[m].append(i % 2 + 1)
            assert len(cols[m]) <= 6
        boards.append(cols)
        features.append(
            [len(c) for c in cols] + [v for c in cols for v in c + [0] * (6 - len(c))]
        )
    original = read(
        [bin / "strategy", "read", db / "incumbent.db", rows[0]["fallback"]], features
    )
    count = 0
    answers = []
    for cols, (m,) in zip(boards, original["plans"], strict=True):
        picks = []
        for r, terms in zip(rows, plans):
            legal = [c for c in r["priority"] if len(cols[c]) < 6]
            choice = m if m in legal else legal[0]
            for k in legal:
                found = False
                for rule in terms:
                    for x, y, owner in rule:
                        count += 1
                        i = k + x
                        j = len(cols[k]) + y
                        if not (
                            0 <= i < 7 and 0 <= j < len(cols[i]) and cols[i][j] == owner
                        ):
                            break
                    else:
                        found = True
                        break
                if found:
                    choice = k
                    break
            picks.append(choice)
        answers.append(picks)
    return dict(answers=answers, tests=count, fallback_tests=original["tests"])


if __name__ == "__main__":
    print(
        json.dumps(replay(Path(sys.argv[1]), Path(sys.argv[2]), json.load(sys.stdin)))
    )
