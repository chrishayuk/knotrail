"""Local illustrative costs. CPU includes child process startup and JSON handling."""

import resource, time, statistics
from campaign import *


def run(worker, folder):
    pin = json.load(open("result.json"))["model"]["pin"]
    results = {}

    def measure(key, cmd, rows):
        payload = "".join(json.dumps(r) + "\n" for r in rows).encode()

        def cpu():
            r = resource.getrusage(resource.RUSAGE_CHILDREN)
            return r.ru_utime + r.ru_stime

        before = cpu()
        t = time.monotonic()
        out = subprocess.check_output(cmd, input=payload)
        results[key] = dict(
            wall_ms=1000 * (time.monotonic() - t),
            cpu_ms=1000 * (cpu() - before),
            input_bytes=len(payload),
            output_bytes=len(out),
        )
        return out

    db = folder / "model.db"
    assert (
        measure("fit", [worker, db], [dict(op="fit", data=data())]).decode().strip()
        == pin
    )
    results["fit"]["core_bytes"] = db.stat().st_size
    c = [worker, db, pin]
    measure("cold", c, [dict(op="read")])
    measure("relearn", c + ["verify"], [dict(op="read")])
    measure(
        "three_steps",
        c,
        [dict(op="next", observations=b) for b in ([], [False], [False, False])],
    )
    measure(
        "all_wait_controls",
        c,
        [
            dict(op="waiting", rows=[stream(21000 + i, k) for i in range(128)])
            for k in ("inside", "cycles", "absent", "late", "beyond", "early")
        ],
    )
    measure(
        "all_peer_controls",
        c,
        [
            dict(op="sources", rows=[peers(23000 + i, k) for i in range(128)])
            for k in (
                "hidden",
                "visible",
                "swap",
                "visible_swap",
                "both",
                "noise",
                "reverse",
            )
        ],
    )
    return results


if __name__ == "__main__":
    obs = []
    for i in range(7):
        with tempfile.TemporaryDirectory() as d:
            obs.append(run(sys.argv[1], Path(d)))
    print(
        json.dumps(
            {
                k: {
                    x: round(statistics.median(v[k][x] for v in obs), 3)
                    for x in obs[0][k]
                }
                for k in obs[0]
            },
            indent=2,
            sort_keys=True,
        )
    )
