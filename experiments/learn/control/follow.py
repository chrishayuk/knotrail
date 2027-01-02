"""Frozen post-result check on separate paired seeds."""

from campaign import *


def follow(w, path):
    pin = subprocess.check_output(
        [w, path], input=json.dumps(dict(op="fit", data=data())), text=True
    ).strip()
    assert pin == json.load(open("result.json"))["model"]["pin"]

    def ask(**req):
        return json.loads(
            subprocess.check_output([w, path, pin], input=json.dumps(req), text=True)
        )

    out = {"base": pin, "waiting": {}, "peers": {}}
    for k in ["early", "inside", "late", "cycles", "beyond", "absent"]:
        rows = [stream(31000 + i, k) for i in range(128)]
        g = ask(op="fork", rows=rows)
        assert g == ask(op="fork", rows=rows)
        out["variant"] = g["variant"]
        out["restored"] = g["restored"]
        pairs = g["pairs"]
        for s, (x, y) in zip(rows, pairs):
            assert x["audits"] == y["audits"] == 3
            if s & (1 << 28 | 1 << 32):
                assert x == y

        def compare(m):
            base = [(str(i), x[m]) for i, (x, _) in enumerate(pairs)]
            q = ask(
                op="compare",
                baseline=base,
                proposals={"change": [y[m] for _, y in pairs]},
            )["change"]
            return dict(
                original=sum(v for _, v in base),
                edited=sum(y[m] for _, y in pairs),
                gained=q["improved"],
                lost=q["degraded"],
                equal=q["equal"],
            )

        out["waiting"][k] = {
            m: compare(m) for m in ["net", "recovered", "acquired", "lessons", "uses"]
        }
    for k in ["hidden", "visible", "swap", "visible_swap", "both", "noise", "reverse"]:
        rows = [peers(33000 + i, k) for i in range(128)]
        full = ask(op="sources", rows=rows)
        extra = ask(op="different", rows=rows)
        for x, (a, b) in zip(full, extra):
            x.update(difference=a, refresh=b)
            assert a["paid"] == b["paid"] == 96
        out["peers"][k] = {
            a: dict(
                net=sum(r[a]["net"] for r in full) / 4,
                copies=sum(r[a]["duplicates"] for r in full),
                protected=sum(r[a]["protected"] for r in full),
                lost=sum(r[a]["lost"] for r in full),
            )
            for a in full[0]
        }
    return out


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        print(json.dumps(follow(sys.argv[1], Path(d) / "db"), sort_keys=True, indent=2))
