"""Check repository links and run the offline examples from the Markdown sources."""
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]


def blocks(path, language):
    text = (root / path).read_text()
    return re.findall(r"^```" + language + r"\n(.*?)^```", text, re.M | re.S)


def anchors(text):
    """The names that GitHub gives to headings."""
    text = re.sub(r"^```.*?^```", "", text, flags=re.M | re.S)
    names, seen = set(), {}
    for heading in re.findall(r"^#+ +(.*?) *$", text, re.M):
        heading = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading).lower()
        name = re.sub(r"[^\w\- ]", "", heading).replace(" ", "-")
        count = seen.get(name, 0)
        seen[name] = count + 1
        names.add(f"{name}-{count}" if count else name)
    return names


for path in [*root.glob("*.md"), *(root / "docs").rglob("*.md"),
             root / "cli/README.md", root / "workbench/README.md"]:
    for target in re.findall(r"\]\(([^)]+)\)", path.read_text()):
        if "://" in target:
            continue
        name, _, anchor = target.partition("#")
        linked = path.parent / name if name else path
        if not linked.exists():
            raise ValueError(f"{path} links to missing {target}")
        if anchor and linked.suffix == ".md" and anchor not in anchors(linked.read_text()):
            raise ValueError(f"{path} links to missing heading {target}")

guide = "docs/getting-started.md"
released = re.search(r'^version = "((\d+\.\d+)\.\d+)"', (root / "Cargo.toml").read_text(), re.M)
version, line = released.groups()
for name in ["README.md", "cli/README.md", guide]:
    text = (root / name).read_text()
    for pattern, expected in [(r"knotrail(?:-cli)?@=?([\d.]+)", {line, version}),
                              (r"--branch v([\d.]+)", {version}),
                              (r"`knotrail (\d[\d.]*)`", {version})]:
        stale = set(re.findall(pattern, text)) - expected
        if stale:
            raise ValueError(f"{name} names version {stale}, but this is {version}")
program, traversal = blocks(guide, "rust")
if program not in (root / "examples/bill.rs").read_text():
    raise ValueError(f"the first program in {guide} is not examples/bill.rs")
target = root / os.environ.get("CARGO_TARGET_DIR", "target")
subprocess.run(["cargo", "build", "--locked", "-p", "knotrail-cli"], cwd=root, check=True)
# The converter is not in the workspace, and is built into the same directory.
subprocess.run(["cargo", "build", "--locked", "--manifest-path", "convert/Cargo.toml", "--target-dir", target],
               cwd=root, check=True)
with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    env = dict(os.environ, TMPDIR=tmp, PATH=str(target / "debug") + os.pathsep + os.environ["PATH"])

    def run_shell(script):
        out = subprocess.check_output(["sh", "-ec", script], cwd=work, text=True, env=env)
        return [json.loads(line) for line in out.splitlines() if line.startswith("{")]

    rows = run_shell(blocks(guide, "sh")[1])
    assert [(r["result"], r["visits"]) for r in rows if "result" in r] == [
        (["4", "4", "5"], 4), (["1", "1", "3"], 4), (["6", "7", "6", "7", "7", "8"], 10)]
    # The demo is the graph that earlier versions wrote to a file of its own.
    fixture = root / "workbench/Fixtures/grid.ktr"
    subprocess.run([target / "debug/knotrail-convert", fixture, "fixture.db"], cwd=work, check=True,
                   stdout=subprocess.DEVNULL)
    demo, old = run_shell("for file in grid.db fixture.db; do knotrail inspect $file main; done")
    assert demo["state"] == old["state"]
    assert (work / "grid.html").stat().st_size > 0
    (work / "target").symlink_to(target, target_is_directory=True)
    history = run_shell(blocks("docs/cli.md", "sh")[0])
    live = run_shell('tool=target/debug/knotrail\n' + blocks("docs/cli.md", "sh")[1])
    named = [{o["name"]: o.get("value") for o in r["operations"]} for r in live]
    assert [r["payment"] for r in named] == [None, None, None, 30, None, 30, 30, 30, 30]
    assert [r["stock"] for r in named] == [None, 10, 10, 10, 10, 10, 3, 7, 12]
    assert [r["revisions"] for r in history if "revisions" in r] == [3]
    assert [r["result"] for r in history if "result" in r] == [
        ["4", "4", "5"], ["4", "5", "5"], ["4", "4", "5"]]
    (work / "src").mkdir()
    (work / "Cargo.toml").write_text(
        '[package]\nname="guide"\nversion="0.0.0"\nedition="2021"\n[dependencies]\n'
        'knotrail = { path = ' + json.dumps(str(root), ensure_ascii=False) + ', features = ["compute"] }\n')
    for source, expected in [(program, blocks(guide, "text")[0]),
                             (traversal, "[(1, 0.5), (2, 0.0625)]\n")]:
        (work / "src/main.rs").write_text(source)
        shown = subprocess.check_output(
            ["cargo", "run", "--quiet", "--offline", "--target-dir", str(work / "build")],
            cwd=work, text=True)
        assert shown == expected, shown
