import hashlib, json, sys, subprocess, tempfile, time, os, platform
from pathlib import Path

os.chdir(Path(__file__).resolve().parent)
d = Path(tempfile.mkdtemp(prefix="explain-"))
print(d, flush=True)
bin = Path(os.environ["CARGO_TARGET_DIR"]) / "release"
lean = os.environ["LEAN"]
cost = {}


def run(name, cmd, source=None, bad=False):
    with open(d / source if source else os.devnull, "rb") as x, open(
        d / name, "wb"
    ) as y:
        start = time.monotonic()
        p = subprocess.Popen(cmd, stdin=x, stdout=y, stderr=subprocess.STDOUT)
        _, status, r = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        cost[name] = dict(
            wall=time.monotonic() - start,
            cpu=r.ru_utime + r.ru_stime,
            peak_bytes=r.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
        )
    if (p.returncode != 0) != bad:
        raise RuntimeError((name, (d / name).read_text()[:1000]))


def py(name, filename, *args):
    run(name, [sys.executable, "-B", filename, *args])


py("guard.json", "guard.py")
py("correspondences.json", "evidence.py")
py("composition.json", "proofs.py", d, bin / "learn-explain")
py("product.json", "product.py", d / "clauses.json")
run("universal.json", [bin / "universal"], "clauses.json")
py("controls.json", "compare.py", d)
scores = json.loads(Path(d / "controls.json").read_text())
for k, v in scores.items():
    if type(v) == dict and "cpu_ns" in v:
        cost["control-" + k] = dict(cpu_ns=v.pop("cpu_ns"))
(d / "controls.json").write_text(json.dumps(scores, indent=2) + "\n")
run("lean.txt", [lean, d / "Explain.lean"])
run("rejected.log", [lean, d / "Broken.lean"], bad=True)
assert "type mismatch" in (d / "rejected.log").read_text()
lines = (d / "lean.txt").read_text().splitlines()
assert len(lines) == 4 and all(x.endswith("axioms: [propext]") for x in lines)
a = json.loads(Path(d / "product.json").read_text())["arms"]
b = json.loads(Path(d / "universal.json").read_text())
assert not a["proposal"]["individual"] and all(
    a[k]["individual"] for k in ["chosen3", "chosen4"]
)
assert a["chosen3"]["late"] == 0 and a["chosen4"]["late"] == a["proposal"]["late"] > 0
assert (
    not b["new"]["lost_parity"]
    and not b["extra"]["lost_parity"]
    and b["extra"]["added_parity"]
)
files = {
    p.name: hashlib.sha256(p.read_bytes()).hexdigest()
    for p in sorted(d.iterdir())
    if p.suffix in [".lean", ".txt", ".json"]
}
(d / "digest.json").write_text(json.dumps(files, indent=2) + "\n")
(d / "timing.json").write_text(json.dumps(cost, indent=2) + "\n")
if Path("results/digest.json").exists():
    assert json.loads(Path("results/digest.json").read_text()) == files
print("Verified", len(files), "outputs")
