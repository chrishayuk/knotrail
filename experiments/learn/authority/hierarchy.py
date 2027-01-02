"""Attach typed public decisions to a private copy. Check actual executor from a different process."""

import itertools, json, shutil, subprocess, sys, tempfile, time, statistics
from pathlib import Path

client, worker, source = sys.argv[1:4]
points = list(itertools.product(range(7, 17), repeat=2))


def run(arm, tmp):
    path = tmp / arm
    shutil.copyfile(Path(source) / arm, path)
    receipt = json.loads((Path(source) / (arm + ".json")).read_text())
    initial = receipt["pin"]

    def call(mode, request=None):
        return json.loads(
            subprocess.check_output(
                [client, mode, path, "hierarchy", "14"],
                input=json.dumps(request).encode(),
            )
        )

    def execute(pin, root):
        cmd = dict(
            op="hierarchy", query=dict(kind="read", pin=pin, root=root, inputs=points)
        )
        v = json.loads(
            subprocess.check_output([worker, path], input=json.dumps(cmd).encode())
        )
        assert v["ok"]
        return v["answers"]

    def timed(pin):
        ts = []
        for _ in range(9):
            t = time.perf_counter_ns()
            assert execute(pin, 14) == before[14]
            ts.append(time.perf_counter_ns() - t)
        return statistics.median(ts)

    steps = receipt["steps"][11:13]
    roots = [r["root"] for step in steps for r in step["alternatives"] if "root" in r]
    before = {r: execute(initial, r) for r in roots}
    perf0 = call("measure")
    perf0.update(bytes=path.stat().st_size, process_ns=timed(initial))
    nodes = [
        [
            80000,
            "search",
            dict(
                strategy=arm, total_visits=receipt["visits"], budget=receipt["budget"]
            ),
        ]
    ]
    events = []
    # Original search logs don't supply every selection origin. Preserve that gap.
    parents = {}
    for b in receipt["bodies"]:
        i = 100000 + b["id"]
        parents[b["id"]] = i
        events.append(
            dict(
                kind="acquire",
                id=i,
                subject=b["head"],
                parents=[parents[b["prior"]]] if b["prior"] is not None else [],
                offers=[],
                complete=False,
                evidence=[],
                reason="retained native body, original selection origins incomplete",
            )
        )
    ids = []
    for k, step in enumerate(steps):
        offers = []
        for i, a in enumerate(step["alternatives"]):
            n = 81000 + 100 * k + i
            nodes.append(
                [
                    n,
                    "offer",
                    {key: v for key, v in a.items() if type(v) in (int, str, bool)},
                ]
            )
            offers.append(n)
            if "root" in a:
                offers.append(a["root"])
        for r in step["alternatives"]:
            if "root" not in r:
                continue
            root = r["root"]
            selected = root == step["selected"]["root"]
            n = 110000 + root
            ids.append(n)
            answers = before[root]
            assert all(
                ans[0] == (k + 1) * x**4 + x * x * y + y**3
                for (x, y), ans in zip(points, answers, strict=True)
            )
            used = [r["details"]["plan"][side]["id"] for side in ("left", "right")] + [
                r["details"]["term"]["id"],
                r["details"]["transform"][0],
            ]
            events.append(
                dict(
                    kind="acquire",
                    id=n,
                    subject=root,
                    parents=[parents[b] for b in used],
                    offers=offers,
                    complete=False,
                    evidence=[[i, None] for i in [80000] + step["evidence"]],
                    reason=(
                        step["reason"]
                        if selected
                        else "retained for separate assessment"
                    ),
                )
            )
            evidence = []
            for i, ((x, y), [v, cost, *_]) in enumerate(
                zip(points, answers, strict=True)
            ):
                key = 200000 + 1000 * root + i
                nodes.append(
                    [
                        key,
                        "assessment",
                        dict(
                            x=x,
                            y=y,
                            expected=(k + 1) * x**4 + x * x * y + y**3,
                            observed=v,
                            visits=cost,
                        ),
                    ]
                )
                evidence.append([key, "held_" + str(i)])
            events.append(
                dict(
                    kind="qualify",
                    id=n + 1000,
                    acquisition=n,
                    scope="development_grid",
                    evidence=evidence,
                    complete=True,
                    execute=selected,
                    promote=True,
                    reason="all 100 held outputs correct, execute training winner only",
                )
            )
    evidence_pin = call("append", dict(parent=initial, nodes=nodes, events=[]))
    mid = call("measure")
    mid.update(bytes=path.stat().st_size, process_ns=timed(evidence_pin))
    head = call("append", dict(parent=evidence_pin, nodes=[], events=events))
    panel = call("audit")
    assert panel == call("audit") and panel["head"] == head
    assert all(
        row["independence"] == "Unknown"
        for row in panel["entries"]
        if "independence" in row
    )
    assert all(before[r] == execute(head, r) for r in roots)
    perf1 = call("measure")
    perf1.update(bytes=path.stat().st_size, process_ns=timed(head))
    # Consume the promotion of the unselected alternative. This is a prospective
    # controlled decision, separate from the historical polynomial search.
    alt = next(r for r in roots if r != 14 and r != steps[1]["selected"]["root"])
    grant = 111000 + alt
    child = 120000
    # Issue a new selection over the same roots using the alternative as a source.
    winner = steps[1]["selected"]["root"]
    assert sum(x[1] for x in before[winner]) < sum(x[1] for x in before[alt])
    decision = dict(
        kind="acquire",
        id=child,
        subject=winner,
        parents=[grant, 111000 + winner],
        offers=[alt, winner],
        complete=False,
        evidence=[],
        reason="paired cost comparison, retain cheaper root",
    )
    qualify = dict(
        kind="qualify",
        id=child + 1,
        acquisition=child,
        scope="recheck",
        evidence=[[200000 + 1000 * winner, None]],
        complete=False,
        execute=True,
        promote=False,
        reason="diagnostic on one input",
    )
    second = call("append", dict(parent=head, nodes=[], events=[decision, qualify]))
    revoke = dict(
        kind="revoke",
        id=child + 2,
        target=grant,
        finding=90001,
        reason="withdraw this source for controlled investigation",
    )
    last = call(
        "append",
        dict(
            parent=second,
            nodes=[[90001, "withdrawal", dict(arm="development")]],
            events=[revoke],
        ),
    )
    records = {r["id"]: r for r in call("audit")["entries"]}
    assert all(records[i]["revoked"] == last for i in [grant, child, child + 1])
    assert records[child + 1]["current"] is None and records[111000 + winner][
        "current"
    ] == [True, True]
    assert all(execute(last, r) == before[r] for r in roots)
    # Reassess under a new decision ID. Prior descendants require their own review.
    restore = next(e.copy() for e in events if e["id"] == grant)
    restore.update(id=child + 3, reason="independent policy reset on the same evidence")
    end = call("append", dict(parent=last, nodes=[], events=[restore]))
    final = {r["id"]: r for r in call("audit")["entries"]}
    assert (
        final[child + 3]["current"] == [False, True]
        and final[child + 1]["current"] is None
    )
    assert before[14] == execute(initial, 14)
    # Check both candidates again after the controlled policy reset.
    assert all(before[r] == execute(end, r) for r in [alt, winner])
    decision.update(id=child + 4, parents=[child + 3, 111000 + winner])
    qualify.update(
        id=child + 5,
        acquisition=child + 4,
        evidence=[[200000 + 1000 * winner + i, "held_" + str(i)] for i in range(100)],
        reason="rechecked entire same panel after source restored",
    )
    end = call("append", dict(parent=end, nodes=[], events=[decision, qualify]))
    final = {r["id"]: r for r in call("audit")["entries"]}
    assert (
        final[child + 5]["current"] == [True, False]
        and final[child + 1]["current"] is None
    )
    assert final[child + 5]["independence"].startswith("Overlap")
    search = next(u[3][1] for u in records[110014]["uses"] if u[3][0] == "search")
    assert search["strategy"] == arm and search["total_visits"] == receipt["visits"]
    if len(sys.argv) == 5:
        dest = Path(sys.argv[4]) / arm
        if dest.exists():
            raise FileExistsError(dest)
        shutil.copyfile(path, dest)
    return dict(
        executable=initial,
        reviewed=head,
        final=end,
        roots=roots,
        entries=len(final),
        checked=sum(map(len, before.values())),
        historical_independence="Unknown",
        withdrawn=[grant, child, child + 1],
        work=search["total_visits"],
        rechecked="Overlap",
    ), [perf0, mid, perf1]


with tempfile.TemporaryDirectory() as t:
    results = {}
    perf = {}
    for arm in ["adaptive-1", "wide-1"]:
        results[arm], perf[arm] = run(arm, Path(t))
    a, b = results.values()
    assert (
        a["executable"] == b["executable"]
        and a["reviewed"] != b["reviewed"]
        and a["work"] != b["work"]
    )
    print(json.dumps(results, indent=2))
    print(json.dumps(perf, indent=2), file=sys.stderr)
