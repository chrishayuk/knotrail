"""Repeatable measurement. Keep process time and peak RSS separate from simulated costs."""

import sys, json, os, subprocess, time, hashlib, tempfile
from pathlib import Path

root = Path(__file__).resolve().parent
os.chdir(root)
d = Path(tempfile.mkdtemp(prefix="preserve-"))
print(d, flush=True)
b = Path(os.environ["CARGO_TARGET_DIR"]) / "release"
times = {}


def go(name, cmd, source=None):
    y = d / name
    with open(d / source if source else os.devnull, "rb") as a, open(y, "wb") as f:
        t = time.monotonic()
        p = subprocess.Popen(list(map(str, cmd)), stdin=a, stdout=f)
        _, status, r = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        assert p.returncode == 0, (name, p.returncode)
        times[name] = dict(
            cpu=r.ru_utime + r.ru_stime,
            wall=time.monotonic() - t,
            peak=r.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
        )


def py(script, *args):
    return [sys.executable, "-B", script, *args]


worker = b / "learn-preserve"
go("compile.log", py("analyse.py", d))
go("split.log", py("split.py", d))
go("discovery.txt", py("algebra.py", d, "fit"))
go("fit.json", [worker, "fit", d / "model.db", d / "proof.json"], "train.jsonl")
go("cold.json", [worker, "cold", d / "model.db"], "test.jsonl")
go("fast.json", py("fast.py", d))
go("algebra.json", py("algebra.py", d, "cold"))
go("replay.json", [worker, "replay"], "witness.jsonl")
go("forward.json", [worker, "forward"], "policies.json")
go("exact.json", py("baseline.py"))
go("report.json", py("audit.py", d))
go("review.log", [b / "scope", "write", d / "model.db"], "report.json")
go("states.jsonl", [b / "scope", "cold", d / "model.db"])
go("restored.log", [worker, "cold", d / "model.db"], "test.jsonl")
assert (d / "restored.log").read_bytes() == (d / "cold.json").read_bytes()
go("inputs.jsonl", py("../preservation/generate.py", "panel"))
go("futures.json", [b / "futures", d / "report.json"], "inputs.jsonl")
go("panels.jsonl", [b / "learn-preservation", "panel"], "inputs.jsonl")
assert (
    hashlib.sha256((d / "panels.jsonl").read_bytes()).hexdigest()
    == Path("../preservation/evidence/panel.sha256").read_text().strip()
)
go("statistics.json", py("statistics_control.py"), "panels.jsonl")


def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


manifest = {
    p.name: digest(p)
    for p in sorted(d.iterdir())
    if p.suffix in [".json", ".jsonl", ".txt"]
}
(d / "outputs.sha256.json").write_text(json.dumps(manifest, indent=2) + "\n")
(d / "cost.json").write_text(json.dumps(times, indent=2) + "\n")
if Path("evidence/outputs.sha256.json").exists():
    assert manifest == json.load(open("evidence/outputs.sha256.json"))
    print("Matched", len(manifest), "receipt hashes")
