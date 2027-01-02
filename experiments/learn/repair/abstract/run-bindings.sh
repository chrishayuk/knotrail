#!/bin/sh
set -eu
export WORKER=${WORKER:-/private/tmp/learn-unify-016-v1}
export INVENT=${INVENT:-$HOME/chris-source/knotrail-learn-qualification/LEARN-INVENT-001/bin/invent}
export WORK=${WORK:-$(mktemp -d)}
python3 -B bindings.py
