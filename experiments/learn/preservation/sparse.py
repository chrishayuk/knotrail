from pathlib import Path
import sys, tempfile, shutil, subprocess, json

target = Path(sys.argv[1])


def call(*args):
    return json.loads(subprocess.check_output([str(x) for x in args]))


out = []
with tempfile.TemporaryDirectory() as root:
    root = Path(root)
    init = root / "original"
    init.mkdir()
    fit = call(target / "scale", "fit", init / "db", 100000, 300000)
    state = call(target / "scale", "read", init / "db", 100000, 300000)["state"]
    for count in [1, 100, 1000, 4526]:
        for layout in ["close", "spread"]:
            for j in range(3):
                with tempfile.TemporaryDirectory() as scratch:
                    tmp = Path(scratch) / "copy"
                    shutil.copytree(init, tmp)

                    def size():
                        return sum(
                            p.stat().st_size for p in tmp.rglob("*") if p.is_file()
                        )

                    before = size()
                    a = call(
                        target / "sparse", tmp / "db", fit["pin"], count, layout, "edit"
                    )
                    after = size()
                    b = call(
                        target / "sparse",
                        tmp / "db",
                        a["pin"],
                        count,
                        layout,
                        "restore",
                    )
                    assert a["prior"] == state and b["prior"] != state
                    assert (
                        call(target / "scale", "read", tmp / "db", 100000, 300000)[
                            "state"
                        ]
                        == state
                    )
                    out.append(
                        dict(
                            count=count,
                            layout=layout,
                            base=fit["pin"],
                            edited=a,
                            growth=after - before,
                            restored=b,
                        )
                    )
print(json.dumps(out, indent=2))
