"""Post-freeze audit. No exact-label signal is available to a decision programme."""

import os, sys, json
from pathlib import Path
from collections import Counter
import numpy as np
from scipy.special import betainc, betaincinv
from scipy.stats import binom

root = Path(__file__).resolve().parent
d = Path(sys.argv[1]).resolve()
panels = [json.loads(s) for s in (d / "panels.jsonl").read_text().splitlines()]
history = json.load(open(d / "recover.json"))
cold = json.load(open(d / "cold.json"))
assert len(panels) == 16 and len(history["events"]) == 192
assert cold["head"] == history["head"] and cold["choices"] == [
    e["chosen"] for e in history["events"]
]
ps = list(map(tuple, panels[0]["policies"]))
assert all(v["policies"] == panels[0]["policies"] for v in panels)
sys.path.insert(0, str(root.parent / "invent-control"))
os.chdir(root.parent / "invent-control")
import oracle

assert set(ps) == set(oracle.pool()) and len(ps) == 455


def truth(shift):
    a, b, c = [(7, 26), (17, 25), (49, 13)] if shift else [(12, 25), (12, 25), (44, 16)]
    qs = ps + [oracle.base]
    v = list(
        zip(oracle.family(qs, *a), oracle.family(qs, *b, True), oracle.family(qs, *c))
    )
    ref = v[-1]
    return [
        (
            x[2][2] - ref[2][2],
            min(x[i][m] - ref[i][m] for i in (0, 1) for m in (1, 2)),
            sum(u[0] - w[0] for u, w in zip(x, ref)),
        )
        for x in v[:-1]
    ]


def charge(b):
    return b["steps"] + 1000 * b["audits"] + 10 * (b["edits"] + b["uses"])


def convert(o):
    if isinstance(o, np.generic):
        return o.item()
    raise TypeError(str(o))


def audit_stream(laws):
    out = {}
    for name in [0, 1, 2, 3, "greedy", "periodic", "chosen"]:
        phases = []
        for phase in range(3):
            z = Counter()
            for j, e in enumerate(history["events"]):
                if j % 48 // 16 != phase:
                    continue
                arm = e[name] if isinstance(name, str) else name
                z["plan" + str(arm)] += 1
                r = e["arms"][arm]
                bill = (charge(r["bill"]) + charge(r["assess"])) / 1000
                z["cost"] += bill
                z["net"] -= bill
                z["observed"] += r["pay"] / 1000
                if r["approved"]:
                    y, p, g = laws[int(phase == 1)][r["candidate"]]
                    z["approved"] += 1
                    z["damage"] += int(p < 0)
                    z["good"] += int(y > 0 and p >= 0 and g * 100000 > bill)
                    z["net"] += float(g) * 100000
            phases.append(dict(z))
        out[str(name)] = phases
    return out


def intervals(x, n, t):
    # Per-tail CP limits. Separate gain and loss probabilities refer to paired roots.
    return np.where(x == 0, 0, betaincinv(x, n - x + 1, t)), np.where(
        x == n, 1, betaincinv(x + 1, n - x, 1 - t)
    )


def decisions(rows, n, looks=1):
    def read(k):
        return np.array([[y[k] for y in x] for x in rows])

    assert (read("n") == n).all()
    net = read("delta")
    screen = (read("effect") > 0) & (net * 100000000 > bill * n)
    delta, discord = read("protected"), read("discordant")
    win = (discord + delta) // 2
    loss = discord - win
    assert (win + loss == discord).all() and (win - loss == delta).all()

    def paired(ok, harm):
        return np.where(harm.any(axis=2), -1, np.where(ok.all(axis=2), 1, 0))

    tail = 0.05 / (4 * 2 * looks)
    lo1, hi1 = intervals(win, n, tail / 2)
    lo2, hi2 = intervals(loss, n, tail / 2)
    lower, upper = lo1 - hi2, hi1 - lo2
    exact = paired(
        binom.cdf(loss, discord, 0.5) <= tail, binom.cdf(win, discord, 0.5) <= tail
    )
    prob = betainc(win + 0.5, loss + 0.5, 0.5)
    methods = {
        "sign": paired(delta >= 0, delta < 0),
        "exact": exact,
        "bayes": paired(prob <= tail, 1 - prob <= tail),
    }
    for pct in [0, 1, 2]:
        methods["bound" + str(pct)] = paired(lower >= -pct / 100, upper < -pct / 100)
    return methods, screen, net


def summary(s, screen, margin=0, mask=None):
    m = np.ones(s.shape, bool) if mask is None else mask
    truth = np.broadcast_to(
        np.array(
            [e > 0 and 100000000 * g > bill and p >= -margin for e, p, g in laws[0]]
        ),
        m.shape,
    )
    damage = np.broadcast_to(np.array([p < -margin for e, p, g in laws[0]]), m.shape)
    y = m & screen & (s == 1)
    return dict(
        qualified=y.sum(),
        valid=(y & truth).sum(),
        false=(y & ~truth).sum(),
        damage=(y & damage).sum(),
        eligible=(m & truth).sum(),
        missed=(m & ~y & truth).sum(),
        screened_out=(m & ~screen).sum(),
        harm_signal=(m & screen & (s == -1)).sum(),
        wrong_harm_signal=(m & screen & (s == -1) & ~damage).sum(),
        unresolved=(m & screen & (s == 0)).sum(),
        valid_zero=(y & base_good).sum(),
    )


laws = [truth(False), truth(True)]
# Keep the original representative discovery bill fixed for diagnostics.
bill = json.loads((root.parent / "judgement/report.json").read_text())["bill_for_panel"]
base_good = np.array([e > 0 and p >= 0 and g * 100000000 > bill for e, p, g in laws[0]])
assert base_good.sum() == 6
original = [oracle.family(ps + [oracle.base], 12, 25, c) for c in [False, True]]
out = {
    "exact_preservation": [
        dict(
            policy=q,
            protected=[str(x[i][k] - x[-1][k]) for x in original for k in (1, 2)],
        )
        for i, q in enumerate(ps)
        if base_good[i]
    ],
    "stream": audit_stream(laws),
    "fixed": {},
    "sequential": {},
    "target": {},
    "bill": bill,
}
seq = {}
for step, n in enumerate([128, 640, 2048]):
    rows = [[x["stages"][step] for x in z["rows"]] for z in panels]
    m, s, net = decisions(rows, n)
    out["fixed"][n] = {
        k: summary(st, s, int(k[-1]) / 100 if k.startswith("bound") else 0)
        for k, st in m.items()
    }
    if n == 2048:
        examples = []
        for status in (1, 1, -1, 0):
            i, j = next(
                (int(i), int(j))
                for i, j in np.argwhere((m["bound2"] == status) & s)
                if all(x["edit"] != j for x in examples)
            )
            examples.append(
                dict(panel=i, edit=j, status=status, policy=ps[j], **rows[i][j])
            )
        (d / "examples.json").write_text(json.dumps(examples, indent=2) + "\n")
    if not step:
        shortlist = np.zeros_like(s)
        for i in range(len(panels)):
            if s[i].any():
                shortlist[i, np.argmax(np.where(s[i], net[i], -(10**10)))] = True
        pilot_screen = s.copy()
    multi, _, _ = decisions(rows, n, 3)
    for k in ["exact", "bound0", "bound1", "bound2"]:
        if not step:
            seq[k] = [np.zeros_like(net), np.zeros_like(s), np.zeros_like(net)]
        status, passed, used = seq[k]
        live = status == 0
        passed[live] = s[live]
        used[live] = n
        status[live] = multi[k][live]
for k, (status, passed, used) in seq.items():
    out["sequential"][k] = dict(
        **summary(status, passed, int(k[-1]) / 100 if k.startswith("bound") else 0),
        roots=used.sum(),
        at_128=(used == 128).sum(),
        at_640=(used == 640).sum(),
        at_2048=(used == 2048).sum()
    )
blind = [[x["blind"] for x in z["rows"]] for z in panels]
methods, passed, _ = decisions(blind, 1408)
out["independent"] = {
    k: summary(st, passed, int(k[-1]) / 100 if k.startswith("bound") else 0, shortlist)
    for k, st in methods.items()
}
z = np.array([[v["challenge"] for v in p["rows"]] for p in panels])
assert np.all(z[:, :, 0, 0] == z[:, :, 1, 0]) and np.all(z[:, :, 1, 0] == z[:, :, 2, 0])
for i, k in enumerate(["uniform", "reachable", "learned"]):
    x = z[:, :, i, :]
    assert np.all(x[:, :, 1] <= x[:, :, 5])
    out["target"][k] = dict(
        zip(
            [
                "calls",
                "distinctions",
                "damages",
                "uses",
                "excluded",
                "all_distinctions",
            ],
            x.sum(axis=(0, 1)),
        )
    )
    out["target"][k]["challenge_bill"] = float(
        (3.064 * x[:, :, 0] + 0.01 * x[:, :, 3]).sum()
    )
    out["target"][k]["by_panel"] = x[:, :, 1].sum(axis=1).tolist()
picks = json.load(open(d / "picks.json"))
assert [r["baseline"] for r in picks] == list(shortlist.argmax(axis=1))
for i, k in enumerate(["uniform", "reachable", "learned"]):
    chosen = np.zeros_like(shortlist)
    for j, r in enumerate(picks):
        chosen[j, r["challenged"][i]] = True
    out["target"][k]["review"] = summary(methods["sign"], passed, mask=chosen)
    out["target"][k]["review_exact"] = summary(methods["exact"], passed, mask=chosen)
    out["target"][k]["changed_choices"] = sum(
        r["challenged"][i] != r["baseline"] for r in picks
    )
out["target"]["possible_calls"] = 16 * 455 * 512 * 2
out["diagnostic_full_cost"] = sum(
    (2048 * 3 * 456) * 3.064
    + 0.01 * (z["prior_uses"] + sum(sum(x["uses"]) for x in z["rows"]))
    for z in panels
)
print(json.dumps(out, default=convert, indent=2))
