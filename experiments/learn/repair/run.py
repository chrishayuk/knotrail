from pathlib import Path
from time import perf_counter
import json, tempfile
import arithmetic, policy, inherited


def main():
    d = Path(tempfile.mkdtemp(prefix="repair-"))
    print(d, flush=True)
    times = {}

    def record(key, f):
        t = perf_counter()
        x = f()
        times[key] = perf_counter() - t
        (d / (key + ".json")).write_text(json.dumps(x, sort_keys=True, indent=2) + "\n")
        return x

    record("witnesses", policy.witness)
    arms = record("guards", lambda: policy.audit(d))
    record("stress", lambda: policy.followup(arms))
    signed = record("signed", lambda: inherited.acquire(d))
    result = record("arithmetic", lambda: arithmetic.setup(d, signed))
    control = record("reference", lambda: arithmetic.crosscheck(result["native"]))
    print(result["native"]["check"])
    print(
        "Independently exclusive successes",
        control["support_bits"][1:3],
        control["support_bits"][4],
    )
    manifest = Path("deterministic.json")
    if manifest.exists():
        from hashlib import sha256

        expected = json.loads(manifest.read_text())
        for name, digest in expected.items():
            assert sha256((d / name).read_bytes()).hexdigest() == digest, name
        print("Verified", len(expected), "deterministic outputs")
    (d / "times.json").write_text(json.dumps(times, indent=2) + "\n")
    print(times)


if __name__ == "__main__":
    main()
