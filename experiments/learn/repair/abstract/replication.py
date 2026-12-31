"""Fit in separate processes, then score all pinned models with frozen adapters."""

from pathlib import Path
import os, sys, subprocess, json, random, shutil

R = Path(os.environ["REP"])
P = R / "experiments/learn/repair/represent"
sys.path.insert(0, str(P))
os.environ["CARGO_TARGET_DIR"] = str(R)
import engine as e
import study

e.BIN = study.BIN = R / "bin"
import evaluate as ev

W = Path(os.environ["WORK"])
seeds = [150101, 150102, 150103]


def key(line):
    b = e.board(line.split()[0])
    return min(str(b), str(b[::-1]))


def start():
    src = (P.parent / "strategy/endgames.rs").read_text()
    seen = set(map(key, (R / "roots.txt").read_text().splitlines()))
    assert len(seen) == 14336
    shutil.copyfile(R / "game.rs", W / "game.rs")
    for seed in seeds:
        d = W / str(seed)
        d.mkdir()
        (W / "gen.rs").write_text(
            src.replace("17030;", str(seed) + ";").replace(
                "seen.len() < 3072", "seen.len() < 10000"
            )
        )
        subprocess.check_call(
            ["rustc", "+1.88.0", "--edition=2021", "-O", W / "gen.rs", "-o", W / "gen"]
        )
        p = subprocess.run([W / "gen"], capture_output=True, text=True, check=True)
        lines = []
        skips = 0
        for row in p.stdout.splitlines():
            k = key(row)
            if k in seen:
                skips += 1
                continue
            seen.add(k)
            lines.append(row)
            if len(lines) == 9216:
                break
        assert len(lines) == 9216
        (d / "roots.txt").write_text("\n" * 3072 + "\n".join(lines[:7168]) + "\n")
        (d / "held.txt").write_text("\n".join(lines[7168:]) + "\n")
        (d / "generation.json").write_text(
            json.dumps(
                dict(
                    seed=seed,
                    skips=skips,
                    work=p.stderr.strip(),
                    held=e.digest(lines[7168:]),
                )
            )
        )
        print(seed, "generated", flush=True)


def fit():
    e.ARCH = e.WORK
    parts = e.data()
    e.fit("prefix", parts, True)
    e.finalists()
    p = ev.load("prefix_fit")
    z = ev.load("deep_fit")
    assert p["probes"] + z["probes"] <= 100000000
    # The prefix search and fixed-union control are distinct.
    e.fit("grid", parts)
    a = list(range(42))
    random.Random(3016).shuffle(a)
    e.fit("scramble", e.data(a))
    gold = [dict(op="Subtract", arg=i) for i in (0, 1)]
    review = [
        (e.sample(p, k), y == 1)
        for p, s in map(e.unpack, (W / "roots.txt").read_text().splitlines()[9216:])
        for k, y in enumerate(s)
        if y != -2
    ]
    e.fit(
        "fixed", [sum(parts, []), review, []], True, finalists=[gold], parent="supplied"
    )
    checks = {}
    for name in ("prefix", "deep", "grid", "fixed", "scramble"):
        g = e.worker(name, "inspect", {})
        passed = [
            ev.verify.certify(g["plan"], g["rules"], w, h)
            for w, h in [(7, 6), (8, 7), (9, 6)]
        ]
        # A scrambled nonempty fit has no physical coordinate certificate.
        accepted = (
            [] if name == "scramble" else sorted(set.intersection(*map(set, passed)))
        )
        pin = ev.qualify(
            name,
            accepted,
            "Lab only. P1 legal nonterminal. Gravity. Connect four. 7x6, 8x7, 9x6.",
        )
        checks[name] = dict(
            pin=pin,
            accepted=accepted,
            independent=passed if name != "scramble" else [[], [], []],
        )
    e.save("checks.json", checks)


def score():
    ev.BIN = R / "bin"
    shutil.copyfile(R / "graphs/incumbent.db", W / "incumbent.db")
    shutil.copyfile(P / "results/concordance.json", W / "concordance.json")
    roots = list(map(e.unpack, (W / "held.txt").read_text().splitlines()))
    r = ev.held(roots)
    plan = ev.load("deep_graph")["plan"]
    clauses = {frozenset(map(tuple, x["tests"])) for x in ev.load("concordance")}
    selected = ev.load("checks")["deep"]["accepted"]
    acquired = {
        frozenset(map(tuple, ev.load("deep_graph")["rules"][i]["tests"]))
        for i in selected
    }
    r["acquired"] = len(acquired)
    r["recovered"] = len(acquired & clauses)
    r["replicated"] = (
        plan == [dict(op="Subtract", arg=i) for i in (0, 1)]
        and acquired == clauses
        and r["scores"]["deep"]["actions"] == r["scores"]["supplied"]["actions"]
    )
    r["training"] = {}
    for name in ("prefix", "deep", "grid", "fixed", "scramble"):
        model = ev.load(name + "_fit")
        r["training"][name] = dict(
            plan=model["plan"],
            probes=model["probes"],
            pin=model["pin"],
            cost=sum(t["tests"] for t in model["trials"]),
            blocks=model["blocks"],
            qualified=len(ev.load("checks")[name]["accepted"]),
        )
    # Reflection preserves gravity. Exchanging sides is an experimental intervention.
    rows = []
    truth = []
    for p, s in roots:
        b = e.board(p)
        for m, y in enumerate(s):
            if y == -2:
                continue
            o = e.sample(p, m)
            for mirror, swap in [
                (False, False),
                (True, False),
                (False, True),
                (True, True),
            ]:
                rows.append(
                    dict(
                        key=6 - m if mirror else m,
                        facts=[
                            [6 - x if mirror else x, h, 3 - v if swap else v]
                            for x, h, v in o["facts"]
                        ],
                    )
                )
                truth.append(ev.verify.win(o["facts"], m, len(b[m]), 1 + int(swap)))
    hit, n = ev.predict("deep", ev.load("checks")["deep"]["pin"], rows)
    r["roles"] = dict(
        tests=n,
        actions=len(rows) // 4,
        errors=[sum(a != b for a, b in zip(hit[i::4], truth[i::4])) for i in range(4)],
        wrong_role=sum(a != b for a, b in zip(hit[::4], truth[2::4])),
    )
    r["generation"] = ev.load("generation")
    e.save("result.json", r)
    print(r["replicated"], r["scores"]["deep"], flush=True)


def batch():
    start()
    for mode in ["fit", "score"]:
        for seed in seeds:
            d = W / str(seed)
            subprocess.check_call(
                [sys.executable, "-B", __file__, mode],
                env=dict(os.environ, WORK=str(d)),
            )
    e.save(
        "replication.json",
        [(json.loads((W / str(s) / "result.json").read_text())) for s in seeds],
    )


if __name__ == "__main__":
    {"batch": batch, "fit": fit, "score": score}[sys.argv[1]]()
