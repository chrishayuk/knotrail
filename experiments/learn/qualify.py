"""Run the isolated ARCH consumers against the extracted release package."""

import csv
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent
LIB = HERE.parents[1] / "crates/knotrail-learn"
PY = [sys.executable, "-B"]


MANIFESTS = {
    6: "4f28dbf854f2732bbc675659dd31efe719161fec3bfa69056543b23a56c93f58",
    7: "df2143c11aab53add795c0e85e84cb1402fb364abd9421ea9dfd318183df8a7a",
    8: "2049b937058c73ad62f6b1aba579bd451a17831a6c6eb73d1b75940fe208947c",
}


def snapshot(parent, study):
    base = parent / f"knotrail-learn-arch-00{study}"
    digest = hashlib.sha256((base / "SHA256SUMS").read_bytes()).hexdigest()
    if digest != MANIFESTS[study]:
        raise ValueError(f"Different ARCH-00{study} input manifest")
    return base


def run(*args, cwd=HERE, **opts):
    subprocess.run(args, cwd=cwd, check=True, **opts)


def cargo(cwd, verb, *args):
    run("cargo", verb, "--offline", "--locked", *args, cwd=cwd)


def unpack(source, dest):
    with tarfile.open(source) as tar:
        tar.extractall(dest, filter="data")


def prepare(tmp):
    target = Path(os.environ.get("CARGO_TARGET_DIR", tmp / "target")).resolve()
    os.environ["CARGO_TARGET_DIR"] = str(target)
    cargo(LIB, "package", "--allow-dirty")
    name = "knotrail-learn-0.1.1"
    unpack(target / "package" / (name + ".crate"), tmp)
    crate = tmp / "crates/knotrail-learn"
    crate.parent.mkdir()
    (tmp / name).rename(crate)
    cargo(crate, "test", "--all-targets")
    runner = tmp / "experiments/learn"
    shutil.copytree(HERE / "src", runner / "src")
    for filename in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(HERE / filename, runner)
    cargo(runner, "build", "--release")
    return target / "release"


def discovery(base, bins):
    run("shasum", "--quiet", "-a", "256", "-c", "SHA256SUMS", cwd=base)
    # Only the original producer can read the old-format fixture.
    cargo(base, "build", "--release", "--bin", "zero_inputs")
    os.environ["ZERO_PROBE"] = str(bins / "zero_inputs")
    for name, root in (("zero", "knotrail-zero"), ("organise", "organise")):
        plan = Path("plans") / (name + ".json")
        assert (base / plan).read_bytes() == (
            LIB / "tests/fixtures" / plan.name
        ).read_bytes()
        command = [
            bins / "compare",
            f"adapters/{name}.py",
            base / "fixtures" / root,
            plan,
        ]
        got = json.loads(subprocess.check_output(command, cwd=base))
        want = json.loads((base / "reports" / plan.name).read_bytes())
        times = "wall_us_control_withheld_restored_repeated"
        assert len(got.pop(times)) == len(want.pop(times)) == 4
        assert got == want, name
        print(name, "matched both histories and both replays", flush=True)


def rows(path):
    with path.open(newline="") as f:
        return list(csv.DictReader(f))


def key(arm, n, panel):
    return f"{arm}/{n}/{panel}"


def pair(row, study):
    arm, n, panel = row["arm"], int(row["n"]), row["panel"]
    prev = {10000: 1000, 1000: 100}.get(n)
    prior = "A-full" if study == 8 and prev == 100 else arm
    a, size = {
        "matched_A": ("A-" + arm.split("-")[-1], n),
        "full_A": ("A-full", n),
        "full": ("A-full", n),
        "previous": (prior, prev),
        "start": (arm, 100),
    }[row["vs"]]
    return [key(a, size, panel), key(arm, n, panel)]


def language(base, bins, tmp, study):
    # Producer-side check of budgets, decisions, repeats and every published row.
    run(*PY, base / "verify.py", cwd=base)
    unpack(base / "evidence.tar.gz", tmp)
    unpack(base / "models.tar.gz", tmp)
    data = tmp / ("results" if study == 7 else "runs")
    expected = rows(base / "report/comparisons.csv")
    jobs = dict(models={}, panels={}, pairs=[pair(r, study) for r in expected])
    for r in rows(base / "report/scores.csv"):
        arm, n, panel = r["arm"], int(r["n"]), r["panel"]
        model = "C-2" if arm == "guard" else arm
        jobs["models"][model] = str(tmp / "models" / model / "model.db")
        d = data / "guard" if arm == "guard" else data / "first" / arm
        jobs["panels"][key(arm, n, panel)] = dict(
            model=model, size=n, pin=r["pin"], dir=str(d), key=f"{n}-{panel}"
        )
    raw = subprocess.check_output([bins / "qlm"], input=json.dumps(jobs).encode())
    for line, want, ids in zip(raw.splitlines(), expected, jobs["pairs"], strict=True):
        got = json.loads(line)
        assert got.pop("pair") == ids
        for field, v in got.items():
            gold = want["unchanged" if field == "same" and study == 7 else field]
            if field in ("gross_gain", "gross_loss", "net_bits"):
                assert math.isclose(v, float(gold), rel_tol=1e-10, abs_tol=1e-8), (
                    ids,
                    field,
                    v,
                    gold,
                )
            else:
                assert v == int(gold), (ids, field, v, gold)
    print(
        f"ARCH-00{study} matched {len(expected)} paired comparisons across {len(jobs['panels'])} panels and {len(jobs['models'])} databases",
        flush=True,
    )


def main():
    if not __debug__:
        raise RuntimeError("Assertions must be enabled")
    parent = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else HERE.parents[2]
    os.environ["PYTHONHASHSEED"] = "0"
    os.environ.pop("PYTHONPATH", None)
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        bins = prepare(tmp)
        discovery(snapshot(parent, 6), bins)
        for study in (7, 8):
            language(snapshot(parent, study), bins, tmp / str(study), study)


if __name__ == "__main__":
    main()
