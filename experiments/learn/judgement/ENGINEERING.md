# Core import and Learn freeze qualification

## Native graph construction

A research-only [first-import prototype](bulk/ordered.rs) streams sorted node declarations, each optionally followed by one complete ordered row. It calls the existing Core Assembler and records edits using Core's own encoder, then seals and publishes a single standard commit. [Harness](bulk/run.py) modifies only a disposable copy of the cached 0.10.2 crate. No packed application records. The baseline writer and both readback paths use released Core 0.10.2. The two binaries ran in separate processes in alternating order, with six trials per cell across [two](bulk/result.json) [runs](bulk/repeat.json).

| Synthetic stories | Writer | Median fit peak MB | Median fit ms | Bytes |
|---:|---|---:|---:|---:|
| 10,000 | Released | 72.12 | 179.8 | 8,593,408 |
| 10,000 | Streamed | 37.85 | 193.3 | 8,593,408 |
| 100,000 | Released | 553.71 | 813.6 | 84,161,584 |
| 100,000 | Streamed | 200.84 | 444.3 | 84,161,584 |

The large case has 227,546 nodes and 418,858 uses, using the earlier synthetic lexical shape. Median peak fit memory fell 63.7%. Fit was 45.4% faster here and slower at the smaller size. These timings are local, with OS caching and variation between runs. There is no storage improvement. Verified readback used the identical format, so differences in read timing cannot establish a faster reader.

Every comparison matched the single-commit pin and graph state. The released reader traversed all records, counted uses, edited a root and reversed that edit in memory. The experimental importer rejects repeated or unsorted declarations, absent targets, duplicated owner rows, mismatched owners, removals, wrong edit counts and a producer error. The [interruption check](bulk/check.rs) exits partway through the input and after sealing. Both fresh readers saw no published head. Exiting just after publication left the entire graph and both distinct uses of an equal target. [Recorded statuses](bulk/recovery.txt).

**Limits.** This bounds the incoming edit buffer to the current declaration or row. The assembler still holds identifier arrays, the index build, the change log and staged objects. Total memory scales with the graph. Initial import only. No power failure inside SQLite commit, arbitrary incremental imports, consumer workload, full Core conformance suite against the prototype or durable high-fanout rewrite was tested. Next measure a bounded object sink and external index construction while holding commit identity and atomic visibility fixed.

Run from this directory with a separate temporary build directory for the prototype.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo +1.88.0 build --offline --locked --release --manifest-path ../invent-control/Cargo.toml --bin scale
reference="$CARGO_TARGET_DIR/release/scale"
CARGO_TARGET_DIR="$(mktemp -d)" python3 -B bulk/run.py "$reference" > /tmp/learn-bulk-local.json
```

## Alpha

The local candidate remains at 245e07ea. [Replay script](alpha.sh) checked all 11 frozen hashes, 29 integration tests and two documentation tests. Zero's standalone synthetic consumer reproduced two databases over three processes per database. The Lexical consumer reproduced all five receipts across four processes. The publication conformance client reopened the INVENT worker on the Maths fixture, plus synthetic lexical and game interpreters. All eight pairs of publication and executable pins matched, including resource runs. The publication prototype is outside the alpha.

On 100,000 qualifications in 100 commits, the local database was 78,479,360 bytes. Median full call was 813.78 ms. Binding took 759.87 ms, with median subsequent checked call 13.334 microseconds. The caller must check freshness and discard revoked results. This single resource run measures a lightweight callback. It does not establish end-to-end production performance or 100,000 individual commits.

[Raw alpha log](alpha.log). Replaying alpha.sh requires local consumer worktrees and previous frozen workers at the paths in the script or environment overrides LEXICAL, ZERO, BIN and REPLAY. No evaluation material was shared. No change to Core, Learn, Zero or QLM production code.
