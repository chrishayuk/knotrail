"""Generate an auditable map from the two separately acquired condition sets."""

from evaluate import *
import cold, controls, shutil
from study import cells
from verifier import certificate


def old(k):
    return json.loads((ROOT.parent / "justify/results" / (k + ".json")).read_text())


def run():
    for name in ("conditions.db", "incumbent.db"):
        shutil.copyfile(ARCH / "graphs" / name, WORK / name)
    prior = old("history")
    assert (
        call([BIN / "obligations", "read", WORK / "conditions.db"], {})
        == prior["versions"]
    )
    inspect = call([BIN / "concordance", WORK / "conditions.db"], {})
    assert inspect["head"] == prior["pins"][-1]
    inputs = (ARCH / "roots.txt").read_text().splitlines()
    roots = list(map(unpack, inputs[10240:]))
    trace = cold.replay(BIN, WORK, [p for p, _ in roots])["answers"]
    assert digest(trace) == old("game")["versions"]
    wins = [{i for i, (_, s) in enumerate(roots) if s[v[i]] == 1} for v in zip(*trace)]
    assert [len(w) for w in wins] == [1433, 1538, 1572, 1675, 1565, 1597, 1675]
    assert wins[4] < wins[5] < wins[3] == wins[6] and len(wins[3] - wins[5]) == 78
    save(
        "regression.json",
        dict(
            pins=prior["pins"],
            won=list(map(len, wins)),
            missing=[
                dict(path=roots[i][0], actions=trace[i])
                for i in sorted(wins[3] - wins[5])
            ],
        ),
    )
    # Re-run the previous absolute control and retain the actual scoped placements for inspection.
    for n in ("nominations", "history"):
        save(n + ".json", old(n))
    original = controls.mine
    results = []

    def capture(*args):
        result = original(*args)
        results.append(result)
        return result

    historical = WORK / "earlier"
    historical.mkdir(exist_ok=True)
    for name in ["nominations.json", "history.json", "incumbent.db"]:
        shutil.copyfile(WORK / name, historical / name)
    shutil.copyfile(ARCH / "roots.txt", historical / "roots.txt")
    controls.WORK = historical
    controls.mine = capture
    try:
        controls.run()
    finally:
        controls.mine = original
        controls.WORK = WORK
    assert load("controls") == old("controls")
    rng = random.Random(4801)
    for path, s in map(unpack, inputs[3072:9216]):
        tmp = [i for i, v in enumerate(s) if v != -2]
        rng.shuffle(tmp)
    rng.shuffle(list(range(284)))
    import itertools

    vocab = list(itertools.product(range(7), range(6), (1, 2, 3)))
    rng.shuffle(vocab)
    placements = {}
    for rule in results[-1]["rules"]:
        t = [vocab[i] for i in rule["atoms"]]
        if len([x for x in t if x[-1] == 3]) != 1:
            continue
        ((x, y, _),) = [a for a in t if a[-1] == 3]
        local = frozenset((a - x, b - y, z) for a, b, z in t if z != 3)
        if certificate(local):
            placements.setdefault(local, []).append([x, y])
    assert sum(map(len, placements.values())) == 28
    info = worker("deep", "inspect", {})
    current = {
        frozenset(map(tuple, info["rules"][i]["tests"])): info["ids"][i]
        for i in load("checks")["deep"]["accepted"]
    }
    assert len(current) == 13
    data = []
    labels = {
        (1, 0): "Horizontal",
        (1, 1): "Ascending diagonal",
        (1, -1): "Descending diagonal",
        (0, 1): "Vertical",
    }
    for c, g in zip(prior["versions"][3]["conditions"], inspect["rows"], strict=True):
        ordinal = c["ordinal"]
        r = old("assess")["rules"][ordinal]
        tests = r["tests"]
        t = frozenset(map(tuple, tests))
        assert g["id"] == c["id"] and t == frozenset(
            tuple(n["xyz"]) for n in g["nodes"] if "xyz" in n
        )
        ((axis, slot),) = [
            (name, j + 1)
            for (dx, dy), name in labels.items()
            for j in range(4)
            if t == {(dx * k, dy * k, 1) for k in range(-j, 4 - j) if k}
        ]

        def replay(w, i=None):
            p, m = w[:2]
            b = board(p)
            h = len(b[m])
            a = cells(b, m)
            assert all((tuple(o) in a) == (j != i) for j, o in enumerate(tests))
            y = child_outcome(b, m)
            assert y == (1 if i is None else w[2])
            return dict(path=p, x=m, y=h, result=y, absolute=[m, h] in placements[t])

        data.append(
            dict(
                n=ordinal + 1,
                axis=axis,
                slot=slot,
                graph=g,
                acquired=current[t],
                tests=tests,
                placements=sorted(placements[t]),
                support=r["support"],
                witness=replay(r["witness"]),
                cases=[replay(d["witness"], d["index"]) for d in r["deletions"]],
            )
        )
    save("concordance.json", data)
    lines = [
        "# The 13 acquired conditions",
        "",
        "The landing is (0, 0). Columns increase to the right and rows upwards. Slots run left to right, or bottom to top for vertical. All three occupied squares must belong to the mover. Each row has three verified single-deletion counterexamples in [the accompanying evidence](concordance.json). IDs are local to the two linked graphs.",
        "",
        "Prior findings at `"
        + prior["pins"][3]
        + "`. New acquired clauses at `"
        + info["pin"]
        + "`.",
        "",
        "| Rule | Direction | Slot | Offsets | Fit support | Prior finding | New clause |",
        "|---:|---|---:|---|---:|---:|---:|",
    ]
    for r in data:
        coords = " ".join("(%d,%d)" % (x, y) for x, y, _ in r["tests"])
        lines.append(
            f"| {r['n']} | {r['axis']} | {r['slot']}/4 | {coords} | {r['support']} | {r['graph']['id']} | {r['acquired']} |"
        )
    (WORK / "Geometry.md").write_text("\n".join(lines) + "\n")
