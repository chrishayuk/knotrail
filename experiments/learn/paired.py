"""Run four fresh ARCH-007 training histories with the packaged coordinator."""

import os
from pathlib import Path
import shutil
import sys
import tempfile
import json
import tarfile

from qualify import HERE, LIB, cargo, run, snapshot, unpack


def main():
    if not __debug__:
        raise RuntimeError("Assertions must be enabled")
    parent = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else HERE.parents[2]
    base = snapshot(parent, 7)
    run("shasum", "--quiet", "-a", "256", "-c", "SHA256SUMS", cwd=base)
    with tempfile.TemporaryDirectory() as work:
        scratch = Path(work)
        target = Path(os.environ.get("CARGO_TARGET_DIR", scratch / "target")).resolve()
        os.environ["CARGO_TARGET_DIR"] = str(target)
        cargo(LIB, "package", "--allow-dirty")
        unpack(target / "package/knotrail-learn-0.1.2.crate", scratch)
        root = scratch / "arch007"
        root.mkdir()
        for folder in ("src", "plans", "reference", "data"):
            shutil.copytree(base / folder, root / folder)
        shutil.copy(base / "Cargo.lock", root)
        manifest = (base / "Cargo.toml").read_text()
        assert manifest.rstrip().splitlines()[-1].startswith("serde_json")
        (root / "Cargo.toml").write_text(
            manifest + '\nknotrail-learn = { path = "../knotrail-learn-0.1.2" }\n'
        )
        # Keep every consumer operation intact. Replace only coordinator wiring.
        consumer = root / "src/bin/paired.rs"
        original = consumer.read_text()
        marker = "use coord::*;"
        assert original.count(marker) == 1
        consumer.write_text(
            """use knotrail_learn::*;
fn check(ok:bool, reason:&str) -> Result<()> {
    if ok { Ok(()) } else { Err(Failure::Invalid(reason.into())) }
}
"""
            + original.split(marker)[1]
        )
        (root / "src/coord.rs").unlink()
        # Resolve only the added local package, retaining the producer lock.
        run("cargo", "build", "--offline", "--release", "--bins", cwd=root)
        assert (base / "Cargo.lock").read_text().split("[[package]]")[2:] == [
            block
            for block in (root / "Cargo.lock").read_text().split("[[package]]")[2:]
            if not block.startswith('\nname = "knotrail-learn"')
        ]
        out = scratch / "paired"
        run(target / "release/paired", out, cwd=root)
        with tarfile.open(base / "evidence.tar.gz") as archive:
            names = [
                m
                for m in archive
                if m.isfile() and m.name.startswith("results/paired/")
            ]
            assert {m.name.split("/")[2] for m in names} == {
                "0",
                "1",
                "2",
                "3",
                "paired.json",
            }
            for m in names:
                want = archive.extractfile(m).read()
                got = (scratch / Path(m.name).relative_to("results")).read_bytes()
                if m.name.endswith("/paired.json"):
                    assert json.loads(got) == json.loads(want)
                else:
                    assert got == want, m.name
        print(
            f"Fresh ARCH-007 matched all {len(names)} paired files, including restoration and repeated withholding."
        )


if __name__ == "__main__":
    main()
