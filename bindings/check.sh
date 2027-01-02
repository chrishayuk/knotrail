#!/bin/sh
# Build the C boundary and run the Python tests against it, without installing
# anything. The arguments go to cargo, such as --release. PYTHON names another
# interpreter than python3.
set -eu
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-$PWD/target}/debug"
case " $* " in *" --release "*) target="${target%debug}release" ;; esac
case "$(uname)" in Darwin) library=libknotrail_c.dylib ;; *) library=libknotrail_c.so ;; esac
# First the one that can be asked to panic, since both have the same name.
cargo build --locked -p knotrail-c --lib --features panic "$@"
export KNOTRAIL_PANICS="$target/panics-$library"
cp "$target/$library" "$KNOTRAIL_PANICS"
cargo build --locked -p knotrail-c --lib --example sequence --example arithmetic \
    --example guide "$@"
export KNOTRAIL_LIBRARY="$target/$library"
export KNOTRAIL_SEQUENCE="$target/examples/sequence"
export KNOTRAIL_ARITHMETIC="$target/examples/arithmetic"
export KNOTRAIL_GUIDE="$target/examples/guide"
echo "KNOTRAIL_LIBRARY=$KNOTRAIL_LIBRARY"
export PYTHONPATH="$PWD/bindings/python" PYTHONDONTWRITEBYTECODE=1
"${PYTHON:-python3}" bindings/python/tests/all.py
