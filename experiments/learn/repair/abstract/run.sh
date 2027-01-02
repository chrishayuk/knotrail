#!/bin/sh
set -eu
cd "$(dirname "$0")"
root=${WORK:-$(mktemp -d)}
export REP=${REP:-$HOME/chris-source/knotrail-learn-qualification/LEARN-INVENT-REPRESENT-001-016}
export WORKER=${WORKER:-/private/tmp/learn-unify-016-v1}
export INVENT=${INVENT:-$HOME/chris-source/knotrail-learn-qualification/LEARN-INVENT-001/bin/invent}
(cd "$REP" && shasum -a 256 -c SHA256SUMS > "$root/verified")
WORK="$root" python3 -B replication.py batch
cmp results/replication.json "$root/replication.json"
mkdir "$root/roles"
WORK="$root/roles" python3 -B continuation.py > "$root/continuation.json"
cmp results/continuation.json "$root/continuation.json"
cmp results/roles.json "$root/roles/roles.json"
python3 -B chapter.py > "$root/evidence.json"
WORK="$root" python3 -B challenge.py >"$root/challenge.json"
cmp results/challenge.json "$root/challenge.json"
echo "Verified. See $root"
