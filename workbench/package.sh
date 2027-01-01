#!/bin/bash
# Pack Knotrail Workbench for download, for Apple silicon and Intel.
#
#   workbench/package.sh
#
# Signed ad hoc only, so macOS asks before the first launch. Prints the archive
# and its SHA-256.
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
out="$root/target/package"
libraries="$root/target/native/release"
targets=(aarch64-apple-darwin x86_64-apple-darwin)
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="$out/native"
# Messages about failures name source files. They must not name whose they are.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
export RUSTFLAGS="--remap-path-prefix=$(rustc --print sysroot)=rust \
  --remap-path-prefix=$cargo_home=cargo --remap-path-prefix=$root=knotrail"
export CLANG_MODULE_CACHE_PATH="$out/modules"
export SWIFTPM_MODULECACHE_OVERRIDE="$CLANG_MODULE_CACHE_PATH"

rm -rf "$out/stage"
mkdir -p "$out/stage" "$libraries"
app="$out/stage/Knotrail Workbench.app"
binaries=()
for target in "${targets[@]}"; do
  cargo build --release --locked --target "$target" --manifest-path workbench/bridge/Cargo.toml
  # The Swift package looks for the library in one place.
  cp "$CARGO_TARGET_DIR/$target/release/libknotrail_bridge.a" "$libraries/"
  arch="${target%%-*}"
  arch="${arch/aarch64/arm64}"
  swift=(--disable-sandbox --cache-path "$out/cache" --scratch-path "$out/swift-$arch"
    --triple "$arch-apple-macosx$MACOSX_DEPLOYMENT_TARGET" -c release -debug-info-format none)
  (cd workbench && swift build "${swift[@]}" --product KnotrailWorkbench)
  binaries+=("$(cd workbench && swift build "${swift[@]}" --show-bin-path)/KnotrailWorkbench")
done
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "${binaries[@]}" -output "$app/Contents/MacOS/KnotrailWorkbench"
strip -S -x "$app/Contents/MacOS/KnotrailWorkbench"
cp workbench/Info.plist "$app/Contents/"
cp LICENSE workbench/Fixtures/supply.db workbench/Fixtures/learning.json "$app/Contents/Resources/"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"
if grep -rqaF -e "$root" -e "$HOME" "$app"; then
  echo "the app names a directory of this machine" >&2
  exit 1
fi
codesign --force --sign - "$app"
codesign --verify --strict "$app"
archive="$out/Knotrail-Workbench-$version-macos.zip"
rm -f "$archive"
ditto -c -k --norsrc --keepParent "$app" "$archive"
shasum -a 256 "$archive"
