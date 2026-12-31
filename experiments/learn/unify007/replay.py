"""Generate only synthetic lessons and join opaque development offers. All decisions in Rust."""

import json
import os
import shutil
import subprocess
import tempfile
import itertools
import pathlib

BIN = pathlib.Path(os.environ.get("BIN", "../derive/target/release")).resolve()


def run(name, graph, **request):
    p = subprocess.check_output(
        [BIN / name, graph], text=True, input=json.dumps(request) + "\n"
    )
    reply = json.loads(p)
    assert "error" not in reply, reply
    return reply


def acquire(graph):
    pin = None
    history = []

    def teach(action, **k):
        nonlocal pin
        r = run("invent", graph, pin=pin, op=action, **k)
        if "pin" in r:
            pin = r["pin"]
        if "search" in r:
            history.append(
                {
                    key: r["search"][key]
                    for key in (
                        "ops",
                        "tried",
                        "matches",
                        "signatures",
                        "definition",
                        "visits",
                    )
                }
            )
        return r

    pairs = list(itertools.product(range(4), repeat=2))
    for i, target in enumerate(
        [lambda x, y: max(0, x - 1), lambda x, y: max(0, y - x)]
    ):
        teach(
            "search",
            lessons=[[x, y, target(x, y)] for x, y in pairs],
            pool=pairs,
            depth=3 if not i else 1,
            loops=bool(i),
            guard=False,
            small=True,
            commit=True,
        )
        teach("promote", id=i + 1, enabled=True)
    teach("promote", id=1, enabled=False)
    args = dict(
        lessons=[
            [x, y, int(y > x)]
            for x, y in [*itertools.product([4, 5, 8, 11, 12], repeat=2), (0, 0)]
        ],
        pool=list(itertools.product(range(13), repeat=2)),
        depth=3,
        loops=False,
        guard=False,
        small=True,
    )
    teach("promote", id=2, enabled=False)
    teach("search", commit=False, **args)
    teach("promote", id=2, enabled=True)
    teach("search", commit=True, **args)
    assert history[-2]["matches"] == 0
    return pin, history


def offer(e):
    return dict(
        group=e,
        event=e,
        arm="review",
        permission="once",
        base=0.0,
        pin="paired-v1",
        offer=e,
    )


def interventions(graph, pin):
    def ref(op, **kwargs):
        return run("reference", graph, op=op, **kwargs)

    calls = [
        dict(id=i + 1, definition=3, inputs=xy)
        for i, xy in enumerate(itertools.product([4, 5, 8, 11, 12], repeat=2))
    ]
    teaching = [
        dict(offer(f"s{i}"), gain=1 if y > x else -1, refs=[i])
        for i, (x, y) in enumerate([c["inputs"] for c in calls], 1)
    ]
    fit = ref("fit", pin=pin, mode="context", calls=calls, rows=teaching)
    calls = [
        dict(id=i + 1, definition=3, inputs=xy)
        for i, xy in enumerate([[30, 50], [50, 50], [75, 50], [31, 49], [0, 129]])
    ]
    calls.append(dict(id=6, definition=1, inputs=[1, 2]))
    rows = [dict(offer(f"q{i}"), refs=[k]) for i, k in enumerate([1, 1, 2, 3, 5, 6])]
    q = ref("predict", pin=fit["pin"], calls=calls, rows=rows)
    assert [e["choice"] for e in q["events"]] == ["q0", "q1", None, None, None, None]
    assert q["events"][4]["reason"] == "unavailable"
    assert (
        q["query"]["calls"][1]["value"] == 0 and q["query"]["calls"][4]["value"] is None
    )

    def change(r, k):
        return ref("edit", pin=r["pin"], row=0, port=0, result=k)

    same = change(q, 4)
    assert q["events"] == same["events"] and q["content"] != same["content"]
    off = change(same, None)
    assert off["events"][0]["reason"] == "unavailable"
    moved = change(off, 2)
    assert moved["events"][0]["choice"] is None
    for r in (off, moved):
        assert r["events"][1:] == q["events"][1:]
    back = change(moved, 1)
    assert back["pin"] != q["pin"] and back["content"] == q["content"]
    assert {**back, "pin": q["pin"]} == q == ref("read", pin=q["pin"])
    cut = ref("read", pin=back["pin"], cut=2)
    assert all(e.get("reason") == "unavailable" for e in cut["events"][:5])
    assert cut["events"][5] == q["events"][5] and ref("read", pin=back["pin"]) == back
    before = run(
        "invent",
        graph,
        op="predict",
        pin=pin,
        id=3,
        inputs=[[30, 50], [50, 50], [75, 50]],
    )
    assert [v for v, _ in before["answers"]] == [1, 0, 0]
    return dict(
        pins=[r["pin"] for r in [fit, q, same, off, moved, back]],
        source=pin,
        answers=before["answers"],
        calls=q["query"]["calls"],
        uses=q["query"]["uses"],
    )


def bind_edits(root, events):
    # Run the learned transformations on unseen reference IDs. Only the scorer
    # sees the independently supplied answers and the held input range.
    from cases import cases, evaluate, held, DOMAINS

    graph = root / "transform"
    teaching, _ = cases(198, "difference", 19, "teach")
    model = run(
        "transform",
        graph,
        op="fit",
        policy="teach",
        episodes=teaching,
        limit=5,
        seed=19,
    )
    p = model["pin"]
    rules = run("transform", graph, op="audit", pin=p)["rules"]
    catalog = {r["key"]: r["program"] for r in rules}
    assert len(catalog) == 5
    report = {"training": p}
    for i, domain in enumerate(DOMAINS):
        examples, goals = cases(710 + i, domain, 60, "mix")
        pts = held(domain)
        count = accepted = 0
        for j, e in enumerate(events[domain]):
            assert e["event"] == f"{domain}-{j:03d}"
            arm = int(e["choice"].split("-")[-1])
            sources = [10_000_000 + j * 100 + k for k in (14, 11, 19)]
            bound = run(
                "transform",
                graph,
                op="bind",
                pin=p,
                program=catalog[arm],
                sources=sources,
            )
            wiring = tuple(sources.index(k) for k in bound["references"])
            ex = examples[j]
            passed = all(
                evaluate(domain, x, wiring) == y
                for x, y in zip(ex["inputs"], ex["labels"], strict=True)
            )
            accepted += int(passed)
            if passed:
                count += sum(
                    evaluate(domain, x, wiring) == evaluate(domain, x, goals[j])
                    for x in pts
                )
        assert count == len(pts) * accepted
        report[domain] = dict(granted=len(events[domain]), passed=accepted, held=count)
    return report


def diagnostic(work, source, root, pin):
    data = [json.loads(s) for s in (work / "offers.jsonl").read_text().splitlines()]
    outcomes = {
        r["offer"]: r
        for r in map(json.loads, (work / "outcomes.jsonl").read_text().splitlines())
    }
    assert len(data) == len(outcomes) == 900
    output = {}
    decisions = {}
    for test in ("difference", "sets", "relations"):

        def prepare(training, method):
            rows, calls, last = [], [], None
            for item in data:
                e = item["event"]
                if e.startswith(test + "-") == training:
                    continue
                row = dict(offer(e), arm=item["arm"], offer=item["offer"])
                if training:
                    row["gain"] = float(outcomes[item["offer"]]["success"])
                cue, shared, errors, *counts = item["features"]
                if last != e:
                    last = e
                    refs = []
                    args = list(itertools.permutations(counts, 2))
                    for x, y in args:
                        refs.append(len(calls) + 1)
                        calls.append(dict(id=refs[-1], definition=3, inputs=[x, y]))
                if method == "native":
                    row["refs"] = refs
                else:
                    row["attrs"] = {
                        "pooled": [],
                        "cue": [cue],
                        "counts": counts,
                        "raw": item["features"],
                        "direct": [int(x < y) for x, y in args],
                    }[method]
                rows.append(row)
            return dict(rows=rows, **({"calls": calls} if method == "native" else {}))

        report = {}
        for method in ["pooled", "counts", "raw", "cue", "direct", "native"]:
            db = root / (test + method)
            native = method == "native"
            if native:
                shutil.copyfile(source, db)
            worker = "reference" if native else "authority"
            f = run(
                worker,
                db,
                op="fit",
                mode="context",
                **({"pin": pin} if native else {}),
                **prepare(True, method),
            )
            r = run(worker, db, op="predict", pin=f["pin"], **prepare(False, method))
            assert len(r["events"]) == 60 and not any(
                e["group_overlap"] for e in r["events"]
            )
            if method == "direct":
                direct = r
            choices = [e["choice"] for e in r["events"] if e["choice"] is not None]
            row = dict(
                selected=f["selected"],
                granted=len(choices),
                success=sum(outcomes[i]["success"] for i in choices),
                qualification_visits=sum(outcomes[i]["visits"] for i in choices),
            )
            if native:
                decisions[test] = r["events"]
                assert (
                    r["events"] == direct["events"] and r["scores"] == direct["scores"]
                )
                assert run(worker, db, op="read", pin=r["pin"]) == r
                cut = run(worker, db, op="read", pin=r["pin"], cut=2)
                assert all(e["reason"] == "unavailable" for e in cut["events"])
                row.update(
                    pin=r["pin"],
                    fit_visits=f["fit"]["visits"],
                    query_visits=r["query"]["visits"],
                )
            report[method] = row
        options = [v for v in outcomes.values() if v["event"].startswith(test + "-")]
        report["constant_arm"] = [
            sum(o["success"] for o in options if o["arm"] == i) for i in range(5)
        ]
        report["uniform_expected"] = sum(report["constant_arm"]) / 5
        report["oracle"] = len({o["event"] for o in options if o["success"]})
        output[test] = report
    output["binding"] = bind_edits(root, decisions)
    for domain in decisions:
        assert (
            output[domain]["native"]["success"] == output["binding"][domain]["passed"]
        )
    return output


if __name__ == "__main__":
    import sys

    with tempfile.TemporaryDirectory() as d:
        root = pathlib.Path(d)
        graph = root / "source"
        pin, history = acquire(graph)
        controlled = interventions(shutil.copyfile(graph, root / "controls"), pin)
        panel = diagnostic(pathlib.Path(sys.argv[1]), graph, root, pin)
        print(
            json.dumps(
                dict(history=history, controls=controlled, panel=panel),
                indent=2,
                sort_keys=True,
            )
        )
