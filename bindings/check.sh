#!/bin/sh
# Build the C boundary and run the Python tests against it, without installing
# anything. The arguments go to cargo, such as --release.
set -eu
cd "$(dirname "$0")/.."
cargo build --locked -p knotrail-c --lib --example sequence "$@"
target="${CARGO_TARGET_DIR:-$PWD/target}/debug"
case " $* " in *" --release "*) target="${target%debug}release" ;; esac
case "$(uname)" in Darwin) library=libknotrail_c.dylib ;; *) library=libknotrail_c.so ;; esac
export KNOTRAIL_LIBRARY="$target/$library"
export KNOTRAIL_SEQUENCE="$target/examples/sequence"
echo "KNOTRAIL_LIBRARY=$KNOTRAIL_LIBRARY"
export PYTHONPATH="$PWD/bindings/python" PYTHONDONTWRITEBYTECODE=1
python3 -m unittest discover -s bindings/python/tests
