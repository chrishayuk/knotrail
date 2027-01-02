"""Build and cold-check each native segment in separate processes."""

import json, pathlib, subprocess, sys, tempfile


def run(*args):
    out = subprocess.check_output([sys.argv[1], *map(str, args)])
    return json.loads(out)


def sample(n, width, mode):
    with tempfile.TemporaryDirectory() as tmp:
        dest = pathlib.Path(tmp) / "study.pack"
        row = run("build", mode, n, width, dest)
        cold = run("cold", dest, row["seal"], row["head"], n, mode)
        assert cold["verified"] == n and cold["retained"] == 101
        return {**row, **cold}


def study():
    for size in [100, 1000, 10000, 100000]:
        for width in [100, 1]:
            if width == 1 and size > 10000:
                continue
            for mode in ["shared", "direct"]:
                yield sample(size, width, mode)
        if size <= 1000:
            yield sample(size, 100, "prefix")
    yield sample(100, 1, "prefix")


rows = []
for row in study():
    key = [row["decisions"], row["mode"] == "shared"]
    for old in rows:
        if key == [old["decisions"], old["mode"] == "shared"]:
            assert row["state"] == old["state"]
            if old["width"] == row["width"]:
                assert (old["head"], old["continued"]) == (
                    row["head"],
                    row["continued"],
                )
    rows.append(row)
    print(json.dumps(row, sort_keys=True), flush=True)

if len(sys.argv) > 2:
    with open(sys.argv[2], "x") as out:
        for n in [100, 1000, 10000, 100000]:
            with tempfile.TemporaryDirectory() as tmp:
                dest = pathlib.Path(tmp) / "mixed.pack"
                r = run("mixed", n, dest)
                cold = run("verify", dest, r["seal"], r["head"], n)
                print(json.dumps({**r, **cold}, sort_keys=True), file=out, flush=True)
