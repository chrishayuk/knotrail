# The Python package

[Knotrail outside Rust](bindings.md) · [Publishing the crates](releasing.md)

**On PyPI from v0.11.1.** `pip install knotrail` takes a wheel on the platforms below that are offered, and elsewhere builds from source, which needs Rust. This page says how the package is built, what was tested on which system, and what is done for each release.

```sh
bindings/wheel.sh
```

This builds a wheel for your machine into `target/wheels`. Then it installs the wheel as a user would: in a new environment, in an empty directory elsewhere, with no Rust on the `PATH` and no variable of Knotrail. There it runs two small programs that each continue in a second process, tries four wrong libraries, and runs all tests of the binding.

## How it is built

The binding uses `ctypes` and not the C API of Python. So one wheel for each platform does for all versions of Python, and is tagged `py3-none-<platform>`. [`pyproject.toml`](../pyproject.toml) names [hatchling](https://hatch.pypa.io) and one [hook](../bindings/python/build_library.py), which runs `cargo`, adds the library and its licences, and sets the tag.

| Considered | Why not, or why |
|---|---|
| **hatchling with a hook** | **Chosen.** The tag is one line. Metadata, digests and the source distribution come from a tool that others test. The hook holds only what is particular to Knotrail |
| A build backend of our own | Nothing to download for a build, but we would write archives, metadata and digests ourselves, and follow the standards for them |
| setuptools | Has to be told in several places that a package without an extension module still belongs to one platform |
| maturin | Its `cffi` mode makes another binding, which needs `cffi` at run time. Its `bin` mode is for programs. Neither carries a library for `ctypes` |

The version is that of `Cargo.toml`. `knotrail/_version.py` repeats it, and neither the build nor the tests pass if the two differ. A build leaves the names of your directories out of the library, and the check refuses a wheel that has them.

**The source distribution** has the Rust sources and `Cargo.lock`. Pip uses it where no wheel fits. It needs Rust 1.88, a C compiler for SQLite, and crates.io. Without `cargo` it stops before it builds anything and says so. An editable installation is refused, since the library would not follow the sources. Use `bindings/check.sh`.

## Platforms

| Platform | What ran | Offer it first |
|---|---|---|
| macOS arm64 | Built and tested on macOS 27 with Python 3.9, 3.12 and 3.14 | Yes |
| macOS x86-64 | Built on the same Mac and tested there under Rosetta with Python 3.12. Never on an Intel Mac | Yes |
| Linux x86-64, glibc 2.28 | Built and tested in the `manylinux_2_28` image with Python 3.9 to 3.15, and tested on the Ubuntu of the runner with 3.13 | Yes |
| Linux arm64, glibc 2.28 | The same on a runner with arm64 | Yes |
| Linux x86-64, musl 1.2 | Built and tested in the `musllinux_1_2` image with Python 3.9 to 3.15 | No, see below |
| Windows x86-64 | Built and tried on Windows Server with Python 3.12. With 0.11.0, 5 of 126 tests failed and 184 parts ended in errors. The two small programs passed | No, see below |
| Linux arm64 with musl, Windows arm64, others | Nothing | No |

- **macOS 11 is what the library asks for,** and what the tag says. No test ran on anything as old. SQLite and the library of Rust are built for it too.
- **Python 3.9 is the oldest** that the tests ran with.- **glibc 2.28** is that of the image. It fits Debian 10, Ubuntu 20.04, RHEL 8 and newer. `auditwheel` finds the tag from the finished library.
- **musl** works. But the wheel then has to bring `libgcc_s`, under the GPL with the exception for run-time libraries, and its notice is not in the wheel yet. Until this is decided, pip builds from source on Alpine.
- **Windows** builds, and most of the tests fail there. In 155 of them a read-only opening fails with `invalid uri authority`: Windows gives the path of the file as `\\?\C:\...`, and the URI that SQLite is given takes the part after `file://` as a host. Most other errors follow from that. The engine also syncs a directory after writing a pack, by opening it as a file, and Windows refuses that. It notices only a missing database, not one that was replaced. The last two were read in the source and not run. **So the build from source refuses Windows**, with a message that names both issues. Set `KNOTRAIL_BUILD_ON_WINDOWS=1` to build it anyway, to work on them.

What depends on the system, in v0.8.0:

| | Unix | Windows |
|---|---|---|
| Locks and shared memory | Those of SQLite | Those of SQLite |
| Mapping files into memory | Left to the caller, and not in the binding | The same |
| Sync of a directory | After a pack or a backup | Fails |
| A database that was replaced while open | Noticed by its number | Not noticed |

## Size and contents

The wheel for macOS arm64 has 2.6 MB. Those for Linux had up to 2.2 MB at v0.8.0. More than 5 MB fails the check. A wheel holds:

- the Python files and one library. On macOS it links to `libSystem` and, on arm64, to `libiconv`, both parts of the system. On Linux it needs only what every system with that tag has
- `licenses/LICENSE` in its metadata, which is the Apache licence of Knotrail.
- `knotrail/licenses/THIRD-PARTY.txt`, with the licence files of the 22 or 23 crates that are compiled in. They are under MIT, Apache 2.0, Zlib or the Unlicense. It is made at each build from `Cargo.lock`, and a crate without such a file stops the build. SQLite 3.53.2 is in the public domain, and the file says so.
- `knotrail/licenses/RUST-LIBRARY.html`, the notices that Rust gives for its standard library. A toolchain that lacks them gives a warning, and the check refuses such a wheel.

## When something is wrong

Each of these stops `import knotrail` or the installation:

| Wrong | What you see |
|---|---|
| The library is missing | `ImportError` with its path and the command that installs it again |
| It is damaged, or for another system | `ImportError` with the same, and what the system said. Linux loads a file that was cut off and then ends the process, so the package looks for that itself |
| It has another version | `ImportError` with both versions. A library from before it could say its version is refused too |
| It speaks another format of requests | `WrongFormat` with both numbers |
| `KNOTRAIL_LIBRARY` names no file | `ImportError` with the variable and the path |
| No wheel fits and there is no Rust | pip shows which version of Rust is needed and where to get it |

`KNOTRAIL_LIBRARY` names another library, for work on Knotrail itself. The same checks apply to it. An installed package never needs it.

**Not noticed:** a library in which single bytes changed. With one byte changed, the import went through. Pip checks the digest of a wheel when it installs it, and nothing does afterwards.

## The workflow

[`Wheels`](../.github/workflows/wheels.yml) runs by hand, once it is on `main`, and for pull requests that touch `bindings` or `pyproject.toml`. It builds and tests every row above that says so, and the source distribution with and without Rust. The wheels are kept as artifacts of the run. It can write nothing, has no secrets and uploads to no registry. `Publish to PyPI` calls it and uploads its files. It is apart from the main workflow, so a Mac that never comes delays only itself. Do not make it a required check. Its job on macOS first passed on 2 January 2027, for 0.11.0.

## Before publishing

Publishing is permanent. A version can be yanked but never replaced, and a file name never used again.

**To decide**

- [ ] What a fix to the package alone is called. Its version is that of the engine and nothing else, so it needs a release of the engine too.
- [ ] Whether to offer musl and Windows, for the reasons above. [`Publish to PyPI`](../.github/workflows/publish.yml) leaves both out.
- [ ] Whether to sign the macOS libraries with a Developer ID. They have the signature that the linker makes, which is enough for pip.

The tags up to v0.11.0 have no `version` request in their C library, so the package cannot be built from them. v0.11.1 is the first that is published. It went to PyPI without TestPyPI, which was not set up: the wheels of the `Wheels` run of the tag were installed and tried before the upload was approved.

**To do once**

- [ ] On [PyPI](https://pypi.org/manage/account/publishing/) and on [TestPyPI](https://test.pypi.org/manage/account/publishing/), add a pending trusted publisher: project `knotrail`, owner `chrishayuk`, repository `knotrail`, workflow `publish.yml`, and the environment `pypi` or `testpypi`. No token is needed then. **This does not reserve the name.** Only the first upload does. On 2 January 2027 PyPI had no project `knotrail`. It can still refuse a name that nobody uses, and only an upload shows that.
- [ ] In the settings of the repository, make the environments `pypi` and `testpypi`, and ask for your approval in `pypi`. Without the setting GitHub makes them by itself, and then nobody is asked.

**For each release**

- [ ] Set the version as [the crates do](releasing.md), and in `bindings/python/knotrail/_version.py`.
- [ ] Run `Wheels` for the commit. All jobs of offered platforms pass, **the one on macOS too**.
- [ ] Look at the files: one source distribution and one wheel for each offered platform, all of one version.
- [ ] Upload to TestPyPI: `gh workflow run publish.yml --ref vX.Y.Z -f registry=testpypi`. In an empty directory on a machine without Rust, run `pip install --index-url https://test.pypi.org/simple/ --only-binary :all: knotrail` and the program on the project's page.
- [ ] Upload to PyPI, with `registry=pypi`, and install from there on macOS and Linux.
- [ ] Say in the changelog which platforms have wheels.

## What is missing

- A run on macOS older than 27, on an Intel Mac, and on a system with glibc 2.28 other than the image of the builds.
- Builds that give the same bytes twice on two machines. This was not tried.
- Python without a global lock, PyPy, and several interpreters in one process. None was tried.
- The images and actions of `Wheels` and `Publish to PyPI` are named by digest, Rust by its version, and `build` and `twine` by theirs. Still taken as they come: the installer of Rust, hatchling within `>=1.27,<2`, and what the images install themselves.
- The upload to PyPI builds again and does not send the files that were on TestPyPI.
