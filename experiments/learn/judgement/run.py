"""Generate tapes in a separate process. No access to the reference scorer."""

from pathlib import Path
import json, sys, random, subprocess, resource, time

exe = sys.argv[1]
d = Path(sys.argv[2])
d.mkdir()
db = d / "judgement.db"


def sample(seed, b, shift):
    r = random.Random(seed)
    start, length = (
        [(12, 25), (12, 25), (44, 16)][b]
        if not shift
        else [(7, 26), (17, 25), (49, 13)][b]
    )
    onset = start + int(r.random() * length)
    return [
        int(i >= onset and (b != 1 or (i - onset) % 16 < 8) and r.random() < 0.965)
        for i in range(64)
    ]


def generate(label, start, n, shift=False):
    file = d / (label + ".jsonl")
    with file.open("w") as target:
        for j in range(start, start + n):
            seed = 3000000 + 10000 * j
            episode = {
                k: [
                    [
                        sample(seed + idx * 1800 + b * 600 + i, b, shift)
                        for i in range(size)
                    ]
                    for b in range(3)
                ]
                for idx, (k, size) in enumerate(
                    [
                        ("fit", 128),
                        ("review", 128),
                        ("more", 512),
                        ("check", 512),
                        ("outcome", 512),
                    ]
                )
            }
            target.write(json.dumps(episode, separators=(",", ":")) + "\n")
    return file


timing = {}


def run(name, *args):
    with (d / (name + ".jsonl")).open() as file:
        t = time.perf_counter()
        a = resource.getrusage(resource.RUSAGE_CHILDREN)
        raw = subprocess.check_output([exe, *args], stdin=file)
        b = resource.getrusage(resource.RUSAGE_CHILDREN)
        timing.setdefault(name, []).append(
            [time.perf_counter() - t, b.ru_stime + b.ru_utime - a.ru_stime - a.ru_utime]
        )
    return raw


if len(sys.argv) > 3:
    # Post-result robustness study. Reuse the unchanged panel scorer on 31 new roots.
    for j in range(1, 32):
        label = f"panel{j}"
        generate(label, 120 + j, 1)
        (d / (label + ".json")).write_bytes(run(label, "panel", db))
    sys.exit(0)
generate("train", 0, 48)
trained = run("train", "fit", db)
(d / "train.json").write_bytes(trained)
pin = json.loads(trained)["pins"][1]
print("Frozen", pin, flush=True)
for name, start, n in [("held", 48, 48), ("shift", 96, 24)]:
    generate(name, start, n, name == "shift")
    args = ("test", db, pin, str(n))
    result = run(name, *args)
    assert result == run(name, *args)
    (d / (name + ".json")).write_bytes(result)
    print(name, "replayed", flush=True)
generate("panel", 120, 1)
(d / "panel.json").write_bytes(run("panel", "panel", db))
assert (
    subprocess.run(
        [exe, "test", db, "invalid", "0"], input=b"", capture_output=True
    ).returncode
    != 0
)
(d / "seconds.json").write_text(json.dumps(timing, indent=2) + "\n")
