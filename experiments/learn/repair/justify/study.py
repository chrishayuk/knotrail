from pathlib import Path
from collections import Counter
import os, json, hashlib, subprocess, random, time, itertools

ROOT = Path(__file__).resolve().parent
WORK = Path(os.environ["WORK"])
BIN = Path(os.environ["CARGO_TARGET_DIR"]) / "release"
ARCHIVE = Path(
    os.environ.get(
        "ARCHIVE",
        Path.home()
        / "chris-source/knotrail-learn-qualification/LEARN-INVENT-REPAIR-017-032",
    )
)
order = [3, 2, 4, 1, 5, 0, 6]


def call(cmd, x):
    return json.loads(subprocess.check_output(cmd, input=json.dumps(x).encode()))


def save(name, value):
    (WORK / name).write_text(json.dumps(value, indent=2, sort_keys=True) + "\n")


def digest(x):
    return hashlib.sha256(
        json.dumps(x, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def mine(data, width, minimum):
    req = dict(rows=data, width=width, minimum=minimum)
    output = call([BIN / "conditions"], req)
    output["source"] = digest(req)
    return output


def board(path):
    b = [[] for _ in range(7)]
    for i, k in enumerate(map(int, path)):
        b[k].append(1 + i % 2)
    return b


def cells(b, c):
    return frozenset(
        (x - c, y - len(b[c]), owner)
        for x, col in enumerate(b)
        for y, owner in enumerate(col)
    )


def unpack(line):
    path, rest = line.split(" ", 1)
    return path, json.loads(rest[rest.index("]") + 1 :])


def frozen_input():
    lines = (WORK / "roots.txt").read_text().splitlines()
    learn = [unpack(x) for x in lines[3072:9216]]
    vocab = sorted(
        set(itertools.product(range(-6, 7), range(-5, 6), (1, 2)))
        - {(0, 0, 1), (0, 0, 2)}
    )
    random.Random(33017).shuffle(vocab)
    ids = {v: i for i, v in enumerate(vocab)}
    X = []
    refs = []
    for path, score in learn:
        b = board(path)
        for m, v in enumerate(score):
            if v == -2:
                continue
            row = sorted(ids[x] for x in cells(b, m))
            X.append((row, v == 1))
            refs.append((path, m))
    ans = mine(X, len(vocab), 32)
    for r in ans["rules"]:
        assert X[r["witness"]][1] and set(r["atoms"]) <= set(X[r["witness"]][0])
        r["witness"] = refs[r["witness"]]
        r["tests"] = [vocab[i] for i in r["atoms"]]
    ans.update(rows=len(X), wins=sum(y for _, y in X), vocabulary=vocab)
    save("nominations.json", ans)
    return ans


if __name__ == "__main__":
    r = frozen_input()
    print(r["rows"], r["layers"])
