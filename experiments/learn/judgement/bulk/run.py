"""Inject an experimental first-import path into a disposable copy of released Core."""

from pathlib import Path
import tempfile, shutil, subprocess, sys, os, json

here = Path(__file__).resolve().parent
old = here.parent.parent / "invent-control"
target = Path(os.environ["CARGO_TARGET_DIR"]).resolve()
reg = next((Path.home() / ".cargo/registry/src").glob("*/knotrail-0.10.2"))
with tempfile.TemporaryDirectory() as tmp:
    d = Path(tmp)
    repo = d / "core"
    shutil.copytree(reg, repo)
    p = repo / "src/ordered2"

    def edit(file, a, b):
        file = p / file
        s = file.read_text()
        assert s.count(a) == 1
        file.write_text(s.replace(a, b))

    edit(
        "mod.rs",
        "pub use commit::{commit, Commit};",
        "pub use commit::{commit, Commit, ordered_import};",
    )
    edit("edit.rs", "    fn encode(&self,", "    pub(super) fn encode(&self,")
    with (p / "commit.rs").open("a") as f:
        f.write("\n" + (here / "ordered.rs").read_text())
    app = d / "app"
    app.mkdir()
    (app / "src").mkdir()
    (app / "Cargo.toml").write_text(
        (old / "Cargo.toml")
        .read_text()
        .replace(
            "../../../crates/knotrail-learn",
            str(old.parents[2] / "crates/knotrail-learn"),
        )
        + '\n[patch.crates-io]\nknotrail = {path="../core"}\n'
    )
    shutil.copy(old / "Cargo.lock", app)
    shutil.copy(old / "src/lib.rs", app / "src")
    src = (old / "src/bin/scale.rs").read_text()
    row = src[
        src.index("                let id = (i + 1)") : src.index(
            "            let t1 = ms();"
        )
    ].rstrip()[:-1]
    extra = """
    if a[1]=="stream" {
        let mut repo=Repository::create(path,Durability::Device)?;
        let s=Store::new();
        let nodes=(0..total).flat_map(|i|{
            let mut e=vec![];
            let build=|| -> R<Vec<Edit>>{
                BODY
                Ok(e)
            };
            build().expect("generated shape").into_iter().map(Ok)
        });
        let c=ordered_import(&s,2*total-n,nodes)?;
        let build=ms();
        assert_eq!(repo.head("native")?,None);
        let h=repo.publish("native",&c,&[])?;
        assert_eq!(repo.commits("native")?,Some(1));
        assert_eq!(h,c.admit(&mut Store::new())?);
        println!("{}",json!({"pin":hex(h),"ms":ms(),"build":build}));
        return Ok(())
    }
    """.replace(
        "BODY", row
    )
    (app / "src/main.rs").write_text(
        src.replace('    if a[1] == "fit"', extra + 'if a[1] == "fit"')
    )
    (app / "src/bin").mkdir()
    shutil.copy(here / "check.rs", app / "src/bin/check.rs")
    subprocess.run(
        ["cargo", "+1.88.0", "build", "--release", "--offline"], cwd=app, check=True
    )
    for step, status in [
        ("mid", 71),
        ("empty", 0),
        ("staged", 72),
        ("empty", 0),
        ("published", 73),
        ("full", 0),
    ]:
        status_seen = subprocess.run(
            [target / "release/check", step, d / "interruption.db"]
        ).returncode
        assert status_seen == status, (step, status_seen)
        print(step, status_seen, file=sys.stderr)
    exe = target / "release/learn-invent-control"
    # Reference and readback are compiled with an unmodified released Core.
    reference = Path(sys.argv[1]).resolve()
    sys.argv.append("")
    functions = (old / "scale.py").read_text().split("out = []")[0]
    exec(functions)
    reports = []
    for n in (10000, 100000):
        pin = state = None
        for j in range(3):
            for op in ["fit", "stream"] if j != 1 else ["stream", "fit"]:
                with tempfile.TemporaryDirectory() as temp:
                    db = Path(temp) / "db"
                    sys.argv[1] = exe if op == "stream" else reference
                    fit = run(op, db, n, 300000)
                    sys.argv[1] = reference
                    size = sum(
                        f.stat().st_size for f in Path(temp).rglob("*") if f.is_file()
                    )
                    cold = run("read", db, n, 300000)
                    if pin:
                        assert (pin, state) == (fit["pin"], cold["state"])
                    pin, state = fit["pin"], cold["state"]
                    reports.append(dict(n=n, op=op, fit=fit, cold=cold, size=size))
                    print(n, op, fit["ms"], fit["rss"], size, file=sys.stderr)
    print(json.dumps(reports, indent=2))
