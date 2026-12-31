"""Generated challenge cases. Truth is used only by the assessor."""

from investigate import ask, advance, cold, compile_index, mask, run, summarize
from pathlib import Path
import json
import random
import tempfile
from itertools import product, combinations
from collections import Counter


def features(n=6):
    # Generate every function of at most two binary fields. No selected pair is supplied.
    x = list(product(range(2), repeat=n))
    catalog = {}
    for a, b in combinations(range(n), 2):
        for law in range(16):
            row = tuple((law >> (2 * r[a] + r[b])) & 1 for r in x)
            catalog.setdefault(row, (a, b, law))
    return x, list(map(list, catalog)), list(catalog.values())


def population():
    x, rows, laws = features()
    p = dict(rows=rows, costs=[1] * len(x), observations=[], budget=10)
    idx = compile_index(p)
    stats = {}
    for policy in [
        "worker",
        "split",
        "minimax",
        "fixed",
        "random",
        "random_split",
        "exhaustive",
    ]:
        base = p if policy != "exhaustive" else dict(p, budget=len(x))
        stats[policy] = summarize(
            [run(base, t, policy, idx, seed=i + 900) for i, t in enumerate(rows)]
        )
    # Rotate which genuine dependency is missing. Noisy out-of-family challenge.
    out = Counter()
    for i, truth in enumerate(rows):
        miss = dict(p, rows=rows[:i] + rows[i + 1 :], budget=len(x))
        local = compile_index(miss)
        res = run(miss, truth, "split", local)
        out["premature_agreement" if res["survivors"] else "contradiction"] += 1
        if res["survivors"]:
            wrong = [
                q
                for q in range(len(x))
                if all(
                    miss["rows"][h][q] != truth[q]
                    for h in range(len(miss["rows"]))
                    if all(miss["rows"][h][j] == truth[j] for j in res["path"])
                )
            ]
            unseen = [q for q in range(len(x)) if q not in res["path"]]
            out["one_uniform_check_hits"] += int(
                random.Random(130 + i).choice(unseen) in wrong
            )
            out["all_checks_hit"] += bool(wrong)
    # Omitted alternatives cannot be detected from unanimity alone.
    return dict(
        inputs=len(x), raw=15 * 16, distinct=len(laws), summary=stats, missing=dict(out)
    )


def diagnose(p):
    # All single-observation deletions restoring consistency, including alternatives.
    idx = compile_index(p)
    obs = p["observations"]
    return [
        i
        for i in range(len(obs))
        if mask(dict(p, observations=obs[:i] + obs[i + 1 :]), idx)
    ]


def integrate(tmp):
    x, rows, laws = features()
    result = []
    for k, (a, b) in enumerate(combinations(range(6), 2)):
        db = tmp / f"world{k}"
        truth = [r[a] ^ r[b] for r in x]
        # Free initial lesson. The producer sees no truth on unanswered probes.
        p = dict(rows=rows, costs=[1] * len(x), observations=[[0, 0]], budget=32)
        start = cold(db, "fit", panel=p)
        r = start
        path = []
        while r["next"] is not None:
            assert r == cold(db, "read", pin=r["pin"])
            q = r["next"]
            y = truth[q]
            path.append(q)
            p = advance(p, q, y)
            r = cold(db, "append", pin=r["pin"], observation=[q, y])
            assert r["agreement"] == ask(p)["agreement"]
        assert r["agreement"] == truth and laws[r["survivors"][0]] == (a, b, 6)
        held = len(x) - len(p["observations"])
        prior = r
        # Inject a wrong answer to a previously unqueried input. Do not tell
        # the repair routine which lesson failed or assume the newest one did.
        old = {q for q, _ in p["observations"]}
        q = next(i for i in range(len(x)) if i not in old)
        p = advance(p, q, 1 - truth[q])
        r = cold(db, "append", pin=r["pin"], observation=[q, 1 - truth[q]])
        assert r["state"] == "contradicted"
        skips = diagnose(p)
        initial = len(skips)
        # Pool all consistent single-deletion repairs and ask where they differ.
        challenges = []
        while len(skips) > 1:
            idx = compile_index(p)
            survivors = 0
            for i in skips:
                survivors |= mask(
                    dict(
                        p,
                        observations=p["observations"][:i] + p["observations"][i + 1 :],
                    ),
                    idx,
                )
            plans = [row for j, row in enumerate(rows) if survivors >> j & 1]
            proposal = ask(dict(p, rows=plans, observations=[]))
            j = proposal["next"]
            if j is None:
                break
            challenges.append(j)
            p = advance(p, j, truth[j])
            r = cold(db, "append", pin=r["pin"], observation=[j, truth[j]])
            skips = diagnose(p)
        assert len(skips) == 1
        repaired = cold(db, "withdraw", pin=r["pin"], occurrence=skips[0])
        assert repaired["agreement"] == truth and repaired == cold(
            db, "read", pin=repaired["pin"]
        )
        assert prior == cold(db, "read", pin=prior["pin"])
        assert start == cold(db, "read", pin=start["pin"])
        restored = cold(db, "restore", pin=repaired["pin"], occurrence=skips[0])
        assert (
            restored["content"] == r["content"] and restored["state"] == "contradicted"
        )
        # Same evidence in reverse order, so a newest-first deletion fails.
        reverse = dict(p, observations=p["observations"][::-1])
        bad = len(reverse["observations"]) - 1 - skips[0]
        assert diagnose(reverse) == [bad]
        newest = ask(dict(reverse, observations=reverse["observations"][:-1]))
        result.append(
            dict(
                pair=[a, b],
                path=path,
                held=held,
                initial_repairs=initial,
                extra=challenges,
                rejected_occurrence=skips[0],
                newest_reverse_correct=newest["agreement"] == truth,
                final=repaired["pin"],
                historical=prior["pin"],
                restored_conflict=restored["pin"],
                retained=sum(u == v for u, v in zip(repaired["agreement"], truth)),
            )
        )
    return result


def corners():
    # Three corners, two incompatible completions. A repeat or nuisance
    # probe has no discriminating power. An unobservable final probe is scored too.
    stats = {}
    for design in ["normal", "expensive", "inaccessible"]:
        data = {
            name: []
            for name in [
                "worker",
                "split",
                "random",
                "random_split",
                "cheap",
                "fixed",
                "exhaustive",
                "none",
            ]
        }
        for seed in range(32):
            probes = list(product(range(2), repeat=4))
            random.Random(seed).shuffle(probes)
            rows = [
                [int(a and not b) ^ int(other and b and not a) for a, b, _, _ in probes]
                for other in [0, 1]
            ]
            # Only one missing-corner probe offered among thirteen options.
            costs = [
                (
                    0
                    if (u or v)
                    else {"normal": 1, "expensive": 3, "inaccessible": 0}[design]
                )
                if b and not a
                else 1
                for a, b, u, v in probes
            ]
            seen = [
                i
                for i, (a, b, u, v) in enumerate(probes)
                if (a or not b) and not (u or v)
            ]
            p = dict(
                rows=rows,
                costs=costs,
                observations=[[i, rows[0][i]] for i in seen],
                budget=1,
            )
            for pol in data:
                base = dict(p, budget=sum(costs)) if pol == "exhaustive" else p
                for truth in rows:
                    data[pol].append(run(base, truth, pol, compile_index(p), seed))
        stats[design] = dict(
            stop=ask(p)["stop"], results={k: summarize(v) for k, v in data.items()}
        )
    return stats


def scope():
    # A qualifying change must beat the incumbent in every populated scope.
    # Fixed responses, observed occurrences, and two competing outputs.
    stats = Counter()
    for seed in range(128):
        rng = random.Random(seed)
        for leaf in range(2):
            for group in range(2):
                for j in range(8):
                    changed = j < rng.randint(2, 6)
                    correct = leaf == seed % 2
                    stats[seed, group, leaf, changed, correct] += 1
    report = {}
    for projected, changed_only in product([False, True], repeat=2):
        gain = loss = kept = 0
        for seed in range(128):
            counts = Counter()
            for group, leaf, delta, correct in product(range(2), repeat=4):
                n = stats[seed, group, leaf, delta, correct]
                if delta or not changed_only:
                    counts[leaf if projected else group] += n * (
                        (1 if correct else -1) if delta else 0
                    )
            for group, leaf, correct in product(range(2), repeat=3):
                n = stats[seed, group, leaf, True, correct]
                if counts[leaf if projected else group] > 0:
                    gain += n * correct
                    loss += n * (1 - correct)
                else:
                    kept += n
        report[f"{projected}/{changed_only}"] = dict(
            gain=gain, loss=loss, unchanged_decisions=kept
        )
    assert (
        report["True/True"] == report["True/False"]
        and report["False/True"] == report["False/False"]
    )
    return report


def archive(tmp):
    # Two histories force the same current answer. On witness withdrawal
    # only the supporting history with a second witness still identifies it.
    results = []
    for double in [False, True]:
        db = tmp / f"archive{int(double)}"
        p = dict(
            rows=[[0, 0], [1, 1]],
            observations=[[0, 1], [int(double), 1]],
            costs=[1, 1],
            budget=2,
        )
        before = cold(db, "fit", panel=p)
        after = before
        for i, (src, _) in enumerate(p["observations"]):
            if src == 0:
                after = cold(db, "withdraw", pin=after["pin"], occurrence=i)
        assert before == cold(db, "read", pin=before["pin"])
        assert after["agreement"] == ([1, 1] if double else [None, None])
        results.append(
            dict(
                before=before["agreement"], after=after["agreement"], pin=before["pin"]
            )
        )
    # Query a retired distinction from a cold historical revision. Compacting
    # drops evidence uses but leaves the current answer unchanged.
    db = tmp / "dormant"
    p = dict(
        rows=[[1, 0], [1, 1]], observations=[[0, 1], [1, 1]], costs=[1, 1], budget=2
    )
    old = cold(db, "fit", panel=p)
    hidden = cold(db, "withdraw", pin=old["pin"], occurrence=1)
    assert (
        old["agreement"][0] == hidden["agreement"][0] and hidden["agreement"][1] is None
    )
    archived = cold(db, "read", pin=old["pin"])
    assert archived == old
    back = cold(db, "restore", pin=hidden["pin"], occurrence=1)
    assert back["content"] == old["content"] and back["pin"] != old["pin"]
    # Permute which retired support is revoked after snapshot. One retained
    # membership bit among 8. The discriminating index gets advance notice.
    totals = Counter()
    for witness in range(8):
        for world in range(256):
            for name, j in [
                ("first", 0),
                ("rank", 3),
                ("recent", 7),
                ("random", random.Random(witness * 256 + world).randrange(8)),
                ("targeted", witness),
                ("full", witness),
            ]:
                retained = (
                    {j: (world >> j) & 1}
                    if name != "full"
                    else {i: (world >> i) & 1 for i in range(8)}
                )
                if witness in retained:
                    assert retained[witness] == (world >> witness) & 1
                    totals[name] += 1
    return dict(
        histories=results,
        restored=back["content"],
        known_distinction_coverage=totals,
        tests=2048,
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as td:
        print(
            json.dumps(
                dict(
                    discovery=population(),
                    corners=corners(),
                    scope=scope(),
                    archive=archive(Path(td)),
                    integrated=integrate(Path(td)),
                ),
                indent=2,
            )
        )
