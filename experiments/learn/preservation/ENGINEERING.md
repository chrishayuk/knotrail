# Engineering review | Frozen Learn alpha and native Core

## Release evidence

The frozen Learn source matches the earlier manifest. No production source, dependency or API edits. The research branch carries separate experiments. `bash release.sh` uses the local independent Zero and lexical fixtures and the existing unmodified INVENT consumer described by [the prior runner](../judgement/alpha.sh). These consumer assets are external to the bundle. [Execution log](release.log).

* Rust 1.88, locked offline release build. 29 Learn tests and two doc tests passed. Lexical receipts and two separate Zero histories matched their frozen references. The route tests matched historical pins for Maths, lexical and game fixtures. The execution graph stays closed to extra learning records.
* Nine publication tests and one documentation test passed. The process interruption test ran ten times in total, six before, racing or after cases per run. All 60 reconstructed an admissible state. This covers process exits on this machine. Power failure, filesystem faults, production migration and independent science remain untested here.
* In one 100,000-decision history with batches of 1,000, durable size was 78,479,360 bytes. Cold inspection took 648.9 ms, binding 672.6 ms and the median already-bound execution 13.792 µs over 101 game fixture calls. Revalidating with a fresh execution call took a median 638.7 ms. These numbers measure this synthetic route. Do not extrapolate to an entire consumer model.

Keep the candidate frozen for release review. Confirm production recovery, consumer adoption and resource ceilings independently. Success of a research qualification strategy is outside the release gate.

## Core research

The scripts edit disposable copies of the cached 0.10.2 crate. Replay uses the released reader. All experimental writers preserved the ordinary ordered2 graph, single commit identity and content identity. Each run creates a fresh process and a new database. The 100,000 synthetic story fixture has 227,546 nodes, 418,858 uses and 84,161,584 bytes on disk. The generator and importer are inherited from [the initial streaming study](../judgement/bulk/run.py). Three paired runs per arm in alternating order. Decimal MB. RSS is the peak of the writer process. Time is elapsed fit time and varies markedly with system load.

| Stream variant | Paired standard peak MB | Stream peak MB | Standard ms | Stream ms |
|---|---:|---:|---:|---:|
| Scratch index | 554.09 | 202.31 | 689 | 1,537 |
| Scratch index and buffer reuse | 554.80 | 161.25 | 650 | 1,376 |
| In-memory index and buffer reuse | 554.70 | 170.28 | 1,636 | 991 |

The scratch implementation uses a temporary SQLite index with a 2 MiB configured page cache and no mmap. It checks IDs and endpoints and emits Core's native index ordering. The scratch file reached 35,434,496 bytes. Temporary state is disposable. The sealed graph has no dependency on it. Buffer reuse takes the largest object allocation as the segment destination and moves its payload inside the resulting segment. These techniques reduce peak duplication. The complete staging and sealed segment still scale with graph size. A bounded index cache alone does not make construction bounded.

Each variant also passed the prototype's interruptions during import, after staging and after publication. The imported revision is visible only in the final case. See [scratch and process receipts](bulk/scratch.txt), [scratch](bulk/results.json), [combined](bulk/reuse.json) and [memory](bulk/memory.json). The fastest acceptable next design needs a bounded segment sink and selective external indexing under actual memory pressure. This small fixture gives no basis for defaulting to spill or forecasting peak memory on 10,000 natural stories.

## Sparse revision and validation

[24 native edit and restoration trials](sparse.json) vary 1, 100, 1,000 and 4,526 individual node updates. Each writer checks the expected head, verifies the store, reads individual old values and publishes a new revision. Another process checks the new values and restores previous content. A released reader compares with the initial state. Medians of three at 4,526 changes follow.

| Layout | Disk growth B | Segment B | Verified load ms | Read and prepare edits ms | Commit ms | Publish ms |
|---|---:|---:|---:|---:|---:|---:|
| Adjacent | 385,024 | 378,528 | 57.11 | 2.35 | 2.79 | 12.16 |
| Spread | 4,399,104 | 4,314,736 | 59.43 | 2.97 | 11.35 | 32.91 |

Dispersal costs 11.43 times the growth at equal changed count. The changed nodes span different parts of the synthetic ID space. These numbers measure point updates without relationship rewrites. Investigate sparse page amplification and pinned verification independently. Preserve revision checks, individual identities and reversibility. No packed application records were introduced.

## Reproduction

Run from this directory in a clean temporary build area with cached crates and the Rust 1.88 toolchain. The bulk scripts use a throwaway dependency override. Save stdout to a new location to preserve the recorded measurements.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo +1.88.0 build --release --offline --locked
cargo +1.88.0 build --release --offline --locked --manifest-path ../invent-control/Cargo.toml --bin scale
python3 -B sparse.py "$CARGO_TARGET_DIR/release"
python3 -B bulk/probe.py "$CARGO_TARGET_DIR/release/scale"
REUSE=1 python3 -B bulk/probe.py "$CARGO_TARGET_DIR/release/scale"
REUSE=1 MEMORY=1 python3 -B bulk/probe.py "$CARGO_TARGET_DIR/release/scale"
```
