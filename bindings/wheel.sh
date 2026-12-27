#!/bin/sh
# Build a wheel for this machine and try it. The directory for the wheel is the
# argument, or target/wheels. PYTHON names another interpreter than python3, and
# CHECKED_WITH those to try the wheel with, which is PYTHON if it is not set.
# CARGO_BUILD_TARGET builds for another processor of the same system.
# Nothing is uploaded.
set -eu
cd "$(dirname "$0")/.."
python="${PYTHON:-python3}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
out="${1:-$CARGO_TARGET_DIR/wheels}"
new=$(mktemp -d)
trap 'rm -r "$new"' EXIT
"$python" -m pip wheel --no-deps --no-cache-dir -w "$new" .
case "$(uname)" in
  Darwin) library=libknotrail_c.dylib program=sequence ;;
  Linux)
    library=libknotrail_c.so program=sequence
    # Say which systems it runs on, which only the finished library shows.
    if command -v auditwheel >/dev/null; then
      auditwheel repair -w "$new/repaired" "$new"/*.whl
      rm "$new"/*.whl
      mv "$new"/repaired/*.whl "$new"
    fi ;;
  *) library=knotrail_c.dll program=sequence.exe ;;
esac
built="$CARGO_TARGET_DIR/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}release"
cargo build --release --locked -p knotrail-c --lib --features panic
cp "$built/$library" "$built/panics-$library"
cargo build --release --locked -p knotrail-c --example sequence
wheel=$(ls "$new"/*.whl)
for checker in ${CHECKED_WITH:-$python}; do
  "$checker" bindings/python/check_wheel.py "$wheel" "$built/examples/$program" "$built/panics-$library"
done
mkdir -p "$out"
mv "$new"/*.whl "$out"
ls -l "$out"
