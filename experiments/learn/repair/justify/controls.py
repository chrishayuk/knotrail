"""Post-fit representation and provenance sensitivities."""

from study import *
from verifier import certificate


def run():
    samples = [
        unpack(x) for x in (WORK / "roots.txt").read_text().splitlines()[3072:9216]
    ]
    data = []
    groups = []
    absolute = []
    for p, s in samples:
        b = board(p)
        block = []
        for k, y in enumerate(s):
            if y == -2:
                continue
            block.append(len(data))
            data.append((cells(b, k), y == 1))
            # Distinct absolute board cells and landing. Retain all identities.
            absolute.append(
                (
                    frozenset(
                        (x, j, z) for x, c in enumerate(b) for j, z in enumerate(c)
                    ),
                    (k, len(b[k]), 3),
                )
            )
        groups.append(block)
    vocab = list(
        map(tuple, json.loads((WORK / "nominations.json").read_text())["vocabulary"])
    )
    ids = {v: i for i, v in enumerate(vocab)}
    x = [sorted(ids[a] for a in atoms) for atoms, _ in data]
    y = [v for _, v in data]
    rng = random.Random(4801)
    report = {}
    for name in ["within_root", "renumber", "absolute"]:
        labels = y[:]
        rows = x
        size = len(ids)
        if name == "within_root":
            for group in groups:
                keys = group[:]
                rng.shuffle(keys)
                for j, k in zip(group, keys):
                    labels[j] = y[k]
        if name == "renumber":
            vocab = vocab[:]
            rng.shuffle(vocab)
            ids = {v: i for i, v in enumerate(vocab)}
            rows = [sorted(ids[a] for a in atoms) for atoms, _ in data]
        if name == "absolute":
            v = list(itertools.product(range(7), range(6), (1, 2, 3)))
            rng.shuffle(v)
            mapping = {a: i for i, a in enumerate(v)}
            rows = [sorted(mapping[t] for t in a | {m}) for a, m in absolute]
            size = len(v)
        z = mine(list(zip(rows, labels)), size, 32)
        r = dict(source=z["source"], layers=z["layers"], rules=len(z["rules"]))
        if name != "absolute":
            r["structural_matches"] = sum(
                certificate([vocab[t] for t in rule["atoms"]]) for rule in z["rules"]
            )
        else:
            # Sufficient witnesses must include a placement or work for every legal placement.
            certified = []
            shifted = set()
            for rule in z["rules"]:
                terms = [v[t] for t in rule["atoms"]]
                moves = [(x, y) for x, y, o in terms if o == 3]
                if len(moves) == 1:
                    i, j = moves[0]
                    local = frozenset((x - i, y - j, o) for x, y, o in terms if o != 3)
                    if certificate(local):
                        certified.append(frozenset(terms))
                        shifted.add(local)
            from verifier import wins

            roots = [
                unpack(line)
                for line in (WORK / "roots.txt").read_text().splitlines()[10240:]
            ]
            db = WORK / "incumbent.db"
            # Read the pinned incumbent without using outcome labels.
            pin = json.loads((WORK / "history.json").read_text())["versions"][0][
                "fallback"
            ]
            inputs = []
            for p, _ in roots:
                b = board(p)
                inputs.append(
                    [len(a) for a in b] + [z for a in b for z in a + [0] * (6 - len(a))]
                )
            base = call([BIN / "strategy", "read", db, pin], inputs)["plans"]
            r.update(
                explicit_placement_certificates=len(certified),
                distinct_patterns=len(shifted),
            )
            for key, patterns in [
                ("absolute_scope", certified),
                ("manually_translated", shifted),
            ]:
                hits = opportunities = gained = lost = 0
                for (p, s), (old,) in zip(roots, base, strict=True):
                    b = board(p)
                    legal = [j for j in order if len(b[j]) < 6]
                    if old not in legal:
                        old = legal[0]
                    choice = None
                    for j in legal:
                        local = cells(b, j)
                        table = (
                            {
                                (x, y, z)
                                for x, c in enumerate(b)
                                for y, z in enumerate(c)
                            }
                            | {(j, len(b[j]), 3)}
                            if key == "absolute_scope"
                            else local
                        )
                        good = wins({(x, y) for x, y, z in local if z == 1} | {(0, 0)})
                        opportunities += good
                        if any(t <= table for t in patterns):
                            assert good
                            hits += 1
                            if choice is None:
                                choice = j
                    if choice is None:
                        choice = old
                    gained += s[choice] == 1 and s[old] != 1
                    lost += s[choice] != 1 and s[old] == 1
                r[key] = dict(
                    hits=hits, possible=opportunities, gained=gained, lost=lost
                )
        report[name] = r
    save("controls.json", report)
