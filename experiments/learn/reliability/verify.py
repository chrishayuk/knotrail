"""Predict from issued receipts only, one step at a time, including cold interruptions."""

from campaign import *
from contextlib import contextmanager


@contextmanager
def open_worker(binary, path):
    with subprocess.Popen(
        [binary, path], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
    ) as proc:

        def request(**kw):
            proc.stdin.write(json.dumps(kw) + "\n")
            proc.stdin.flush()
            return json.loads(proc.stdout.readline())

        yield request
        proc.stdin.close()
        assert proc.wait() == 0


def reader(binary, path):
    result = json.load(open("expanded.json"))
    model = result["model"]
    pin = model["pin"]
    assert call(binary, path, [dict(op="fit", data=teaching())]) == [model]
    with open_worker(binary, path) as ask:
        assert ask(op="read", pin=pin) == model
        assert "error" in ask(op="read", pin="wrong")
        assert "error" in ask(
            op="next", pin=pin, history=[], roots=[1, 2, 3], band=[3, 4, 5], target=1
        )
        assert "error" in ask(
            op="resume", pin=pin, n=11, observations=[False], conditional=False
        )
        assert "error" in ask(
            op="resume", pin=pin, n=11, observations=[None, None], conditional=False
        )
        assert "error" in ask(
            op="next",
            pin=pin,
            history=[
                dict(roots=[1, 2, 3], band=[3, 4, 5], pull=[], observed=[], fees=[])
            ],
            roots=[1, 2, 3],
            band=[3, 4, 5],
        )
        assert "error" in ask(op="fit", data=teaching())
    log = {}
    for name in [
        "stable",
        "return",
        "permanent",
        "noise",
        "price",
        "copy",
        "concealed",
        "partial",
    ]:
        rows, _ = stream(71000, name)
        history = []
        prior = None
        for start in [0, 48]:
            with open_worker(binary, path) as ask:
                for e in rows[start : start + 48]:
                    req = dict(
                        op="next",
                        pin=pin,
                        history=history,
                        roots=e["roots"],
                        band=e["band"],
                    )
                    response = ask(**req)
                    if prior is not None:
                        assert prior == response
                    prior = None
                    a = response["offer"]
                    idx = a["pull"]
                    x = [e["signs"][i] for i in idx]
                    act = next(c["action"] for c in a["responses"] if c["signs"] == x)
                    history.append(
                        dict(
                            roots=e["roots"],
                            band=e["band"],
                            pull=idx,
                            observed=x,
                            fees=[e["fees"][i] for i in idx],
                            feedback=e["target"] if act or a["audit"] else None,
                        )
                    )
                if not start:
                    prior = ask(
                        op="next",
                        pin=pin,
                        history=history,
                        roots=rows[48]["roots"],
                        band=rows[48]["band"],
                    )
        (response,) = call(
            binary, path, [dict(op="sources", pin=pin, rows=rows, trace=True)]
        )
        for h, t in zip(history, response["out"]["trace"], strict=True):
            assert (
                all(t[k] == h[k] for k in ("pull", "observed", "feedback"))
                and sum(h["fees"]) == t["charged"]
            )
        log[name] = history
    checked = 0
    with open_worker(binary, path) as ask:
        for key, fee, events in cases():
            if not key.startswith("lex_"):
                continue
            for conditional in [False, True]:
                observed = []
                net = 0
                for e in events:
                    act = ask(
                        op="resume",
                        pin=pin,
                        n=len(events),
                        observations=observed,
                        conditional=conditional,
                    )["action"]
                    net += (
                        e["earned"] if act == "use" else -fee if act == "audit" else 0
                    )
                    observed.append(None if act == "skip" else e["useful"])
                ref = ask(op="recovery", pin=pin, events=events, fee=fee)["out"]
                assert (
                    abs(net - ref["stop_rule" if conditional else "learn"]["net"])
                    < 1.0e-8
                )
                checked += len(observed)
    assert checked == 5986
    print(
        "Prefix replay verified",
        checked,
        "lexical events across both policies and",
        sum(map(len, log.values())),
        "seller decisions",
    )
    return log


if __name__ == "__main__":
    assert __debug__
    with tempfile.TemporaryDirectory() as d:
        log = reader(sys.argv[1], Path(d) / "trial")
    if len(sys.argv) > 2:
        Path(sys.argv[2]).write_text(
            json.dumps(log, sort_keys=True, separators=(",", ":")) + "\n"
        )
