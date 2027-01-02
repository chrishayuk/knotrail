#!/bin/bash
set -eu
cd "$(dirname "$0")"
: "${WORK:?}"
cp "${GAME:-$HOME/chris-source/knotrail-zero/src/game.rs}" "$WORK/game.rs"
echo "7ead1dd1f83dae3dad1311c9b979bdee8da30efd6e8693b11ac2eb013b65a54a  $WORK/game.rs" | shasum -a 256 -c -
sed 's/seen.len() < 3072/seen.len() < 12288/' ../strategy/endgames.rs > "$WORK/endgames.rs"
rustc +1.88.0 --edition=2021 -O "$WORK/endgames.rs" -o "$WORK/offline"
"$WORK/offline" > "$WORK/roots.txt" 2>"$WORK/search.txt"
head -3072 "$WORK/roots.txt" | cmp - "${ARCHIVE:-$HOME/chris-source/knotrail-learn-qualification/LEARN-INVENT-REPAIR-017-032}/roots.txt"
