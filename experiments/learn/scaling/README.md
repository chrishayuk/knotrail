# Native learning history at 100 to 100,000 decisions

This study uses the local Learn 0.2 alpha, Core 0.10.2, release builds and synthetic records. There is no alternate log. The builder creates native commits, advances the validated history and writes the full reachable archive with Core compact_to. A fresh process verifies that segment and reads only its pin, head and benchmark parameters. It validates all decisions, tests current authority, reopens a superseded decision at its exact revision and continues with a withdrawal. All counts, graph states, revisions, pack identities and continuations must replay exactly. File-system caches may be warm.

## Repeated qualification

The producer supplies two definitions, one acquisition, a teaching origin, a shared search family and eight check observations. The workload sizes count additional qualifications. One round assesses 100 independent scopes, each against the same input revision. A later round may change permissions. Candidate counts and one-based round numbers are deterministic declarations. They carry no statistical acceptance rule.

**Direct** uses eight evidence edges per assessment, including their group identifiers. **Shared** references one independent panel of those same eight observations, with no additional dependency on an earlier grant. Both fixtures declare the basis up front, and neither duplicates the actual eight observation nodes. Both submit the full expected evidence for validation. Each native batch has 100 records.

| Qualifications | Direct bytes | Shared bytes | Shared verified load | Shared history validation | One selected row after load |
|---:|---:|---:|---:|---:|---:|
| 100 | 214,144 | 86,816 | 0.11 ms | 0.98 ms | 2.16 µs |
| 1,000 | 2,271,200 | 913,536 | 0.91 ms | 18.46 ms | 3.92 µs |
| 10,000 | 25,097,336 | 10,282,968 | 9.16 ms | 254.69 ms | 3.43 µs |
| 100,000 | 274,621,816 | 110,935,976 | 69.02 ms | 1,216.75 ms | 3.59 µs |

At 100,000 the shared archive is 59.6% smaller. Inspecting a row returns its declaration and resolves the panel. Only the validated history can establish current authority. With a validated index, measured lookup averaged 92 ns including constructing the scope key. A withdrawal and revalidation took 223 µs without erasing the other 99 grants. The read-only current view retained 101 decisions including the acquisition, and took 6.9 ms to construct. Core compaction preserved every causal revision. It removed only 32,064 bytes from the 110,968,040 native segment bytes. A reduced RAM view gives no licence to delete archived history.

**Batch control.** At 10,000 shared assessments, one publication per assessment used 250,807,240 bytes vs 10,282,968 at width 100. The corresponding direct figures were 480,307,752 and 25,097,336 bytes. Within each format we checked that both schedules reached the same final Core state. The histories and intermediate visibility differ. A decision using a previous decision as evidence needs a later commit. We limited one-per-commit controls to 10,000 to bound local memory. This is no claim about 100,000 individually durable transactions.

**Reconstruction control.** Across ten 100-decision direct batches, replaying the entire prefix after each took 272.62 ms total in the history phase vs 26.27 ms to advance. The final and continued pins matched. At width one and 100 decisions the repeat-prefix control already spent 276 ms end to end. See [all recorded rows](results/qualifications.jsonl) for timings and work definitions. The clock for build excludes setup and packing. Individual timings are local observations under concurrent workloads. No CPU guarantee follows from this sample. Repeated evidence expands in the validated view. This study did not measure resident memory or replicate repository filesystem durability.

## PRESERVE and ARCHIVE control

The mixed fixture contains five decisions per family. An initial acquisition receives a promotion grant. An even-numbered descendant uses that exact grant. An odd-numbered descendant instead takes the raw acquisition as its declared historical input. The initial grant is superseded using unrelated evidence. The descendant is then checked on the original panel. This forces the current view to retain a superseded grant whenever its role in selection changes the validity of a later claim.

| Decisions | Full archive bytes | Retained decisions | Selection overlaps | Declared disjoint |
|---:|---:|---:|---:|---:|
| 100 | 207,680 | 90 | 10 | 10 |
| 1,000 | 1,884,952 | 900 | 100 | 100 |
| 10,000 | 20,271,544 | 9,000 | 1,000 | 1,000 |
| 100,000 | 208,231,672 | 90,000 | 10,000 | 10,000 |

All 40,000 acquisitions and 60,000 qualifications in the largest mixed case replayed. A latest-only walk would miss all 10,000 planted overlaps. Revoking an old selection then invalidated the affected child while preserving a current replacement grant and the unexposed sibling. A superseded assessment outside the projection remained independently readable. The full view took 1.77 s to validate, then 52 ms to project. The result depends on this supplied future-operation contract. Deeper chains, incomplete source declarations and large evidence fan-out require separate measurements. [Mixed receipts](results/mixed.jsonl)

## Consumer checks and multiplicity

The separate [authority client](../authority/README.md) replayed the previous synthetic Maths, Zero and lexical response panels and the old INVENT-007 retrospective history with identical results. A second read-only audit used the QLM public synthetic intervention receipts at 76bf22f7. Over 384 separate screens the reported family counts summed to 584,214 candidates. All 9,216 paired deltas reconciled, including 4,666 neutral observations. Counts are per screen and do not measure distinct computations. The source supplied one winning key per screen and omitted full selection ancestry and repeated-round counts. The client left those rounds absent, returned Unknown on all 384 ancestry checks and granted no operational permissions. It did not infer a threshold, estimate a population error rate or fit any model. [Receipt](results/receipt.json)

## Reproduce

Run `sh replay.sh` from this directory with Python 3.10+, Rust 1.88 and cached dependencies. The script checks 17 qualification rows and four mixed rows. Each invocation uses temporary native segments, never a consumer repository. Machine-dependent timing fields are excluded from equality checks. For the optional public lexical intervention audit set QLM to a checkout containing the public commit, then run the following from this directory.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
git -C "$QLM" show 76bf22f7:crates/qlm-lexical/evidence/canonical/paired.jsonl.gz > "$CARGO_TARGET_DIR/pairs.gz"
shasum -a 256 "$CARGO_TARGET_DIR/pairs.gz"
cargo +1.88.0 build --release --offline --locked --bin receipt
gzip -dc "$CARGO_TARGET_DIR/pairs.gz" | "$CARGO_TARGET_DIR/release/receipt" | cmp - results/receipt.json
```

The compressed input digest is 910bd746d063062a72159fb38f366549427b4545f217bcd8c5b0a894fee39db3. Source records remain with QLM.
