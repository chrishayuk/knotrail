# Learn 0.2.0-alpha.1 | Local release review

**Disposition — ready for formal review, release decision open.** The production source is unchanged from 245e07ea. The review build used de19df84, Rust 1.88 and locked dependencies, with Core exactly 0.10.2. The preservation experiments are a separate unpublished workspace. No self-modification, proof checker, statistical margin, deployment gate or storage prototype has been added to Learn.

## Evidence

* The [alpha manifest](../control/alpha.sha256) matched all 11 entries. Cargo packaged 31 files, verified the package, then ran all 29 tests and two documentation tests against the unpacked artifact. [Package log](package.log). The local archive SHA-256 is `40c4334cf95394372837bbbea8bd5a7067e662c412a490cb3489ed13d669240d`. Cargo records the source revision, so builds at a later commit can have different archive digests.
* [Consumer and publication rerun](review.log) matched the lexical receipts, two Zero runs, and reference pins for Maths, lexical and game publication fixtures. Maths invokes the closed-vocabulary INVENT producer on its actual definition. The small lexical and game interpreters are synthetic. These tests establish contract compatibility on the fixtures only. Consumer migration planning must account for the closed executable vocabulary.
* Nine publication tests and one documentation test passed. Ten executions of the six-case interruption matrix, 60 cases in this run, reopened the old or new complete state. The four racing delays per run cannot force a particular internal SQLite interruption. This is process-failure evidence only.
* At 100,000 history entries in batches of 1,000, disk usage remained 78,479,360 bytes. This run took 2.111 s to inspect history after open, 2.765 s to bind, 2.538 s for a median unbound call and 24.458 µs for a median already-bound game fixture call. [Prior run](../preservation/ENGINEERING.md) had 0.649 s historical inspection and 13.792 µs bound. No controlled load or portable timing threshold was imposed. The same pins and byte size do not establish latency stability.

## Decisions needed before release

1. Specify which interfaces ship. [Publication](../publication/README.md) is a separate experimental client. Its interruption and concurrent revocation tests do not turn the alpha crate into a deployment manager. The release claim must name the component enforcing current authority. Producer-supplied evidence completeness and scope declarations remain explicit trust assumptions.
2. Set per-workload limits for peak build memory, durable growth, cold verification, bound execution and restoration. Repeat on representative hardware in isolation and include long consumer histories. The 100,000-decision fixture does not establish a bound for the reported 10,000-story lexical peak.
3. Test physical durability under the deployment storage settings on a dedicated disposable power-loss rig. After each interruption verify every reachable dependency and permission, require a complete old or new publication, reject stale activation, and check backup restoration with fresh bindings. No device or host power loss was induced here.
4. Obtain consumer sign-off on live authority and rollback semantics. Earlier snapshots can reproduce historical results. They cannot grant current use. A pure callback result can be discarded after revocation. Effects already sent to external services require a separate application protocol.
5. Treat independent scientific transfer separately. The candidate does not require a successful recursive qualification policy.

## Core locality study

The [prior measurement](../preservation/ENGINEERING.md) found 11.43× disk growth for dispersed updates. The follow-up controls order and number of identity ranges independently. From the same verified native base of 227,546 nodes, prepare 4,526 distinct changes in one revision. For each placement use ascending and descending submission order three times each. Admit to a disposable verified store, inspect state and read all edited values again. [42 receipts](locality.json).

| ID ranges | Native segment bytes |
|---:|---:|
| 1 | 378,528 |
| 4 | 403,048 |
| 16 | 467,776 |
| 64 | 636,968 |
| 256 | 1,048,400 |
| 1,024 | 2,529,760 |
| 4,526 | 4,314,736 |

Reversing input order preserved state and segment size at all seven placements. Every reversed sequence had a different revision pin. Sorting changes in the application therefore has no demonstrated benefit here and can change lineage. Across placements different logical IDs were edited. This isolates sensitivity to ID dispersion, without demonstrating that a physical remapping of an identical graph will save space. These are prepared segment sizes, excluding database overhead and publication latency.

For Core, compare an internal page-placement or delta writer against the identical ordered edit trace, including content, prior pins, commit identity, reverse links, cold verification and revert. Keep IDs visible and the logical changes identical. The earlier scratch index still staged an entire sealed segment and its smaller memory footprint came with extra time.

## Repetition

`bash locality.sh` requires the offline Rust cache. Run `bash ../preservation/release.sh` with the external consumer fixtures described by [the previous harness](../judgement/alpha.sh). From the crate directory use `cargo +1.88.0 package --offline --locked`, then run `cargo +1.88.0 test --locked --offline --release` inside Cargo's unpacked package. The consumer repositories are not bundled.
