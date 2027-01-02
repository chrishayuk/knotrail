#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
out="$PWD/target"
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="$out/native"
export CLANG_MODULE_CACHE_PATH="$out/swift-home/modules"
export SWIFTPM_MODULECACHE_OVERRIDE="$CLANG_MODULE_CACHE_PATH"
cargo build --release --locked --manifest-path workbench/bridge/Cargo.toml
cd workbench
sw=(--disable-sandbox --cache-path "$out/swift-home/cache" -j 2)
swift test "${sw[@]}"
swift build "${sw[@]}" -c release -debug-info-format none
app="$out/Knotrail Workbench.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp Info.plist "$app/Contents/"
cp Fixtures/supply.db Fixtures/learning.json "$app/Contents/Resources/"
cp .build/release/KnotrailWorkbench "$app/Contents/MacOS/"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app"
