"""Install a wheel as a user would, and try it, also with a wrong library.

python3 bindings/python/check_wheel.py WHEEL [EXAMPLES PANICS]

It makes a virtual environment in a new directory elsewhere, with nothing of
Rust on the PATH and no variable of Knotrail. The directory of the Rust examples
and the library that panics are for the tests of the binding. bindings/wheel.sh
builds them. Without them only the small programs and the wrong libraries are
tried.
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import venv
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
LARGEST = 5_000_000
# Writes a repository, and continues it in another process.
PROGRAM = """
import sys, sysconfig, knotrail as kt
assert kt.__file__.startswith(sysconfig.get_path("platlib")), kt.__file__
total = lambda call: call.observed or sum(i.value * i.use.weight for i in call.inputs)
operations = kt.Operations(
    version=kt.pin(b"bill 1"), run=total, encode=lambda number: number.hex().encode(),
    decode=lambda raw: float.fromhex(raw.decode()))
if sys.argv[1] == "write":
    with kt.Store.create("graphs") as store:
        commit = store.commit([
            kt.PutNode(1, kt.Declaration("Meter")), kt.PutNode(2, kt.Declaration("Bill")),
            kt.SetRow(2, [kt.Use(id=1, target=1, weight=0.3)])], branch="main")
        session = kt.Session(store, commit, operations)
        session.observe({1: 100.0})
        session.save("bill")
else:
    with kt.Store("graphs") as store:
        session = kt.Session.resume(store, "bill", operations)
        session.intervene(0, 1, 50.0)
        print(session.result(0, 2).value)
"""

# The same with the layer that most people begin with.
GRAPH = """
import sys
from knotrail import Graph
if sys.argv[1] == "write":
    graph = Graph()
    x = graph.input("x")
    y = (3 * x + 7).named("y")
    graph.run(y, x=10)
    graph.save("line")
else:
    graph = Graph.open("line")
    print(graph.run(graph["y"], x=20), graph.work.ran)
"""


def fail(message):
    sys.exit(f"check_wheel: {message}")


def inspect(wheel):
    """Everything is there, and nothing about whoever built it."""
    size = wheel.stat().st_size
    with zipfile.ZipFile(wheel) as archive:
        names = archive.namelist()
        library = [name for name in names if re.fullmatch(r"knotrail/\w+\.(dylib|so|dll)", name)]
        wanted = [r".*\.dist-info/licenses/LICENSE", "knotrail/licenses/THIRD-PARTY.txt",
                  "knotrail/licenses/RUST-LIBRARY.html"]
        lacking = [name for name in wanted if not any(re.fullmatch(name, n) for n in names)]
        if len(library) != 1 or lacking:
            fail(f"{wheel.name} has the libraries {library} and lacks {lacking}")
        homes = [str(home) + os.sep for home in (Path.home(), HERE.parents[1])]
        for name in names:
            content = archive.read(name)
            for home in homes:
                if home.encode() in content:
                    fail(f"{name} names the directory {home}")
    print(f"{wheel.name}: {size:,} bytes")
    if size > LARGEST:
        fail(f"more than {LARGEST:,} bytes")


def bare():
    """The variables of a user who never heard of Rust."""
    kept = ("HOME", "LANG", "SYSTEMROOT", "TEMP", "TMP", "TMPDIR", "USERPROFILE")
    names = {name: os.environ[name] for name in kept if name in os.environ}
    system = os.path.join(os.environ.get("SYSTEMROOT", ""), "System32")
    names["PATH"] = system if os.name == "nt" else "/usr/bin:/bin"
    if shutil.which("cargo", path=names["PATH"]):
        fail("there is a cargo in the directories of the system")
    return names


def run(*command, cwd, names, refused=()):
    """Run a command that succeeds, or one that fails and says `refused`."""
    ran = subprocess.run([str(part) for part in command], cwd=cwd, env=names, text=True,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if refused:
        last = ran.stdout.strip().splitlines()[-1:]
        if not ran.returncode or not all(part in ran.stdout for part in refused):
            fail(f"expected a refusal with {refused}, got {ran.returncode}: {ran.stdout}")
        print("  " + "".join(last))
    elif ran.returncode:
        fail(f"{command[1:3]} ended with {ran.returncode}: {ran.stdout}")
    return ran.stdout


def wrong(python, installed, place, names):
    """Each wrong library stops the import with a message that says what to do."""
    library = next(path for path in installed.iterdir()
                   if path.suffix in (".dylib", ".so", ".dll"))

    def broken(name, change, *refused):
        print(f"{name}:")
        copy = place / name.replace(" ", "-") / "knotrail"
        # Compiled files could hide a change made within the same second.
        shutil.copytree(installed, copy, ignore=shutil.ignore_patterns("__pycache__"))
        # Where auditwheel puts libraries that the system may lack.
        if (installed.parent / "knotrail.libs").exists():
            shutil.copytree(installed.parent / "knotrail.libs", copy.parent / "knotrail.libs")
        change(copy)
        run(python, "-c", "import knotrail", cwd=copy.parent, names=names, refused=refused)

    def replaced(file, old, new):
        def change(copy):
            text = (copy / file).read_text(encoding="utf-8")
            if text.count(old) != 1:
                fail(f"{file} does not have {old!r} once")
            (copy / file).write_text(text.replace(old, new), encoding="utf-8")
        return change

    def shortened(copy):
        content = library.read_bytes()
        (copy / library.name).write_bytes(content[:len(content) // 3])

    version = re.search(r'"(.+)"', (installed / "_version.py").read_text(encoding="utf-8")
                        .split("VERSION = ")[1])[1]
    broken("a missing library", lambda copy: (copy / library.name).unlink(),
           "ImportError", "is missing", "pip install")
    broken("a damaged library", shortened, "ImportError", "damaged", "pip install")
    broken("a library of another version", replaced("_version.py", version, "9.9.9"),
           "ImportError", "9.9.9", version, "pip install")
    broken("a library of another format", replaced("_library.py", "\nFORMAT = 2\n",
                                                   "\nFORMAT = 999\n"),
           "WrongFormat", "format 2,", "format 999")


def main():
    if len(sys.argv) not in (2, 4):
        fail(__doc__)
    wheel, *tested = (Path(name).resolve() for name in sys.argv[1:])
    inspect(wheel)
    names = bare()
    with tempfile.TemporaryDirectory() as directory:
        place = Path(directory).resolve()
        venv.create(place / "environment", with_pip=True)
        scripts = place / "environment" / ("Scripts" if os.name == "nt" else "bin")
        python = scripts / ("python.exe" if os.name == "nt" else "python")
        empty = place / "empty"
        empty.mkdir()
        run(python, "-m", "pip", "install", "--no-index", wheel, cwd=empty, names=names)
        run(python, "-c", PROGRAM, "write", cwd=empty, names=names)
        shown = run(python, "-c", PROGRAM, "read", cwd=empty, names=names)
        if shown != "15.0\n":
            fail(f"the small program shows {shown!r}")
        run(python, "-c", GRAPH, "write", cwd=empty, names=names)
        shown = run(python, "-c", GRAPH, "read", cwd=empty, names=names)
        if shown != "67.0 2\n":
            fail(f"the small graph shows {shown!r}")
        print("two small programs: right, also after a restart")
        installed = Path(run(python, "-c", "import knotrail; print(knotrail.__path__[0])",
                             cwd=empty, names=names).strip())
        wrong(python, installed, place, names)
        if tested:
            # These are for the tests alone. The package itself is told nothing.
            examples, panics = tested
            suffix = ".exe" if os.name == "nt" else ""
            told = dict(names, KNOTRAIL_PANICS=str(panics), PYTHONDONTWRITEBYTECODE="1")
            for name in ("sequence", "arithmetic", "guide"):
                told[f"KNOTRAIL_{name.upper()}"] = str(examples / (name + suffix))
            print(run(python, HERE / "tests" / "all.py", cwd=empty, names=told))
    print("check_wheel: all is well")


if __name__ == "__main__":
    main()
