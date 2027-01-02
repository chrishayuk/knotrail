"""Builds the native library into the wheel. Hatchling runs this.

The library does not use the C API of Python, so one wheel for each platform
does for every version of Python.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import sysconfig
import tempfile
from pathlib import Path

from hatchling.builders.hooks.plugin.interface import BuildHookInterface

PACKAGE = "knotrail-c"
SUFFIXES = (".dylib", ".so", ".dll")
OLDEST_MACOS = "11.0"
NO_RUST = """\
Knotrail has no wheel for this platform, or was asked to build from source.
That needs Rust, and there is no `cargo` on the PATH. Install Rust {rust} or
newer from https://rustup.rs and a C compiler, then try again. For the platforms
that have wheels, see
https://github.com/chrishayuk/knotrail/blob/main/docs/python-packaging.md"""
WINDOWS = """\
Knotrail cannot be built for Windows yet. The library builds there, but it
cannot save, and cannot open a repository read-only: see
https://github.com/chrishayuk/knotrail/issues/188 and
https://github.com/chrishayuk/knotrail/issues/163. To build it anyway, to work
on those, set KNOTRAIL_BUILD_ON_WINDOWS=1."""
EDITABLE = """\
Knotrail cannot be installed as editable, since the library would then not
follow the sources. Run bindings/check.sh. It builds the library and shows what
to set KNOTRAIL_LIBRARY and PYTHONPATH to."""


def tag(triple, macos):
    """What pip compares with the machine. Never more than the build knows: on
    Linux only auditwheel can say which other systems the library runs on."""
    machine = triple.split("-")[0]
    if triple.endswith("-apple-darwin"):
        major, minor = (macos.split(".") + ["0"])[:2]
        name = {"aarch64": "arm64"}.get(machine, machine)
        return f"macosx_{major}_{minor}_{name}"
    known = {"x86_64-pc-windows-msvc": "win_amd64", "aarch64-pc-windows-msvc": "win_arm64"}
    if "-linux-" in triple and machine in ("x86_64", "aarch64"):
        return f"linux_{machine}"
    return known.get(triple) or re.sub(r"[-.]", "_", sysconfig.get_platform())


def linked(metadata):
    """The packages from outside that end up in the library, in order."""
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    ahead = [key for key, package in packages.items() if package["name"] == PACKAGE]
    seen = set()
    while ahead:
        key = ahead.pop()
        if key not in seen:
            seen.add(key)
            ahead += [dep["pkg"] for dep in nodes[key]["deps"]
                      if any(kind["kind"] is None for kind in dep["dep_kinds"])]
    outside = [packages[key] for key in seen if packages[key]["source"]]
    return sorted(outside, key=lambda package: (package["name"], package["version"]))


def licences(packages):
    """What the licences of the packages ask to be passed on."""
    parts = ["The native library of Knotrail contains the following packages, the SQLite library\n"
             "that libsqlite3-sys brings, which its authors gave to the public domain, and the\n"
             "standard library of Rust, whose notices are in the file beside this one.\n"]
    for package in packages:
        names = re.compile(r"(licen[cs]e|copying|unlicense|notice|copyright)", re.I)
        files = sorted(file for file in Path(package["manifest_path"]).parent.iterdir()
                       if file.is_file() and names.match(file.name))
        if not files:
            raise LookupError(f"{package['name']} {package['version']} has no licence file")
        parts.append(f"{'=' * 80}\n{package['name']} {package['version']}\n"
                     f"{package['license']}\n{package['repository'] or ''}\n")
        parts += [f"{'-' * 80}\n{file.name}\n\n{file.read_text(encoding='utf-8')}" for file in files]
    return "\n".join(parts)


class BuildLibrary(BuildHookInterface):
    PLUGIN_NAME = "custom"

    def initialize(self, version, build_data):
        root = Path(self.root)
        manifest = (root / "Cargo.toml").read_text(encoding="utf-8")
        engine = re.search(r'^version = "(.+)"$', manifest, re.M)[1]
        ours = root / "bindings/python/knotrail/_version.py"
        if f'VERSION = "{engine}"' not in ours.read_text(encoding="utf-8").splitlines():
            self.app.abort(f"{ours} does not name version {engine} of Cargo.toml")
        if sys.platform == "win32" and not os.environ.get("KNOTRAIL_BUILD_ON_WINDOWS"):
            self.app.abort(WINDOWS)
        if version == "editable":
            self.app.abort(EDITABLE)
        if not shutil.which("cargo"):
            rust = re.search(r'^rust-version = "(.+)"$', manifest, re.M)[1]
            self.app.abort(NO_RUST.format(rust=rust))

        host = re.search(r"^host: (.+)$", self.run("rustc", "-vV"), re.M)[1]
        triple = os.environ.get("CARGO_BUILD_TARGET") or host
        environment = self.environment(triple)
        library = self.build(triple, environment)
        self.scratch = tempfile.TemporaryDirectory()
        notices = Path(self.scratch.name, "THIRD-PARTY.txt")
        metadata = json.loads(self.run(
            "cargo", "metadata", "--locked", "--format-version=1", f"--filter-platform={triple}"))
        notices.write_text(licences(linked(metadata)), encoding="utf-8")

        include = build_data["force_include"]
        include[library] = f"knotrail/{Path(library).name}"
        include[str(notices)] = "knotrail/licenses/THIRD-PARTY.txt"
        # Toolchains that do not come from rustup may lack it.
        rust = Path(self.sysroot(), "share/doc/rust/COPYRIGHT-library.html")
        if rust.exists():
            include[str(rust)] = "knotrail/licenses/RUST-LIBRARY.html"
        else:
            self.app.display_warning(f"No notices of Rust's library at {rust}. "
                                     "Do not pass this wheel on.")
        build_data["pure_python"] = False
        macos = environment.get("MACOSX_DEPLOYMENT_TARGET", "")
        build_data["tag"] = f"py3-none-{tag(triple, macos)}"

    def finalize(self, version, build_data, artifact_path):
        self.scratch.cleanup()

    def run(self, *command, **options):
        ran = subprocess.run(command, cwd=self.root, stdout=subprocess.PIPE, encoding="utf-8",
                             **options)
        if ran.returncode:
            self.app.abort(f"`{' '.join(command)}` failed, see above")
        return ran.stdout

    def sysroot(self):
        return self.run("rustc", "--print=sysroot").strip()

    def environment(self, triple):
        """Leaves the directories of whoever builds out of the library."""
        environment = dict(os.environ)
        encoded = environment.pop("CARGO_ENCODED_RUSTFLAGS", "")
        flags = encoded.split("\x1f") if encoded else environment.pop("RUSTFLAGS", "").split()
        home = environment.get("CARGO_HOME") or os.path.join(os.path.expanduser("~"), ".cargo")
        known = {home: "cargo", self.root: "knotrail", self.sysroot(): "rust"}
        flags += [f"--remap-path-prefix={path}={name}" for path, name in known.items()]
        if "-musl" in triple:
            flags.append("-Ctarget-feature=-crt-static")  # Or there is no shared library.
        environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
        if triple.endswith("-apple-darwin"):
            environment.setdefault("MACOSX_DEPLOYMENT_TARGET", OLDEST_MACOS)
        return environment

    def build(self, triple, environment):
        own = ["-Cstrip=symbols"]
        if triple.endswith("-apple-darwin"):
            own.append("-Clink-arg=-Wl,-install_name,@rpath/libknotrail_c.dylib")
        messages = self.run(
            "cargo", "rustc", "--release", "--locked", "-p", PACKAGE, "--lib",
            "--message-format=json-render-diagnostics", "--", *own, env=environment)
        for line in messages.splitlines():
            message = json.loads(line)
            if message["reason"] == "compiler-artifact" and "cdylib" in message["target"]["kind"]:
                for name in message["filenames"]:
                    if name.endswith(SUFFIXES):
                        return name
        self.app.abort(f"cargo built no shared library for {triple}")
