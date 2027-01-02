# Native Learn benchmarks for v0.1.0

Can a learner benefit from its history without sacrificing capabilities it still needs? In a small curriculum built to reward reuse, inherited discovery found all 128 solutions within the candidate cap. Starting each search empty found 58. **Total work remains an open question.** The inherited learner made 272,000 extra checks while ordering proposals. Three earlier solutions also survived failed updates in the empty arm, so it answered 61 panels perfectly.

[Stage results](CUMULATIVE.md) · [Native measurements](reports/native.json) · [Historical regressions](HISTORICAL.md) · [Timing samples](reports/arm64-macos.json)

## Baseline identity

The baseline measures [knotrail-learn 0.1.0](https://crates.io/crates/knotrail-learn/0.1.0) with Core 0.10.2. The measured library source and manifest match the release tag `knotrail-learn-v0.1.0` at `56ecf214`. The native and cumulative reports also reproduced exactly using the published Learn package in a standalone test checkout with no path dependency. Its registry SHA-256 is `233eaea475588f21d4105cb20282065d5ae434fcc466b88c91b6e6e518734285`.

Preserve the v0.1.0 inputs, expected scientific reports and local timing samples as a reference. Run future candidates against the same protocol. Give any changed task or scoring rule a separate protocol and report. Compare time on the same machine, toolchain and build profile.

## Run independently

Use Rust 1.88 or later, a C compiler for bundled SQLite, Python 3 and the [cached dependencies](README.md#package-checks). The Rust and Python programs need no consumer installations, archived data or services. All learning policies here belong to small experimental subjects. These programs exercise the public Learn crate and the published Core graph API. Neither library depends on them.

From the repository root run the following.

```sh
scripts/check-learn.sh
scripts/bench-learn.sh
python3 experiments/learn/benchmark.py --scale all --repeat 5
```

| Question | Evidence |
|---|---|
| Correctness | Crate contracts and exhaustive accounting over 4,096 pairs of three-case panels with missing observations |
| Scientific | The twelve named checks and the cumulative experiment with five discovery strategies |
| Adversarial | Reordered and duplicate identities, incomplete and contradictory evidence, stale priorities and pins, lossy summaries, 16 branching histories of 64 edits and seven historical controls |
| Performance | Fresh processes at three sizes. Only costs and counts are reported. Wall time and peak memory have no pass threshold. |

The scientific script prints the path to both generated reports. It checks the native JSON and the digest of all 640 cumulative stage receipts, including failed searches. A mismatch calls for review of the experiment, observations and costs. Keep the baseline for the previous protocol when a scientific question changes. An improvement is neither required nor assumed. Real consumer parity, migration costs and release approval remain separate.

## LEARN-BENCH-001 through 012

The [selector fixture](worlds/main.rs) offers four executable projections. A single observation leaves two possible slots. Two independent observations identify one. Ambiguity and contradiction both prevent acquisition. The [search fixture](worlds/discovery.rs) enumerates candidates in order. Promotion offers a previously acquired slot first. Withholding omits that priority while leaving the same slot discoverable through enumeration. Both arms inspect the same two ordered examples for every trial. A missed answer is a scored failure on the new task. An unauthorised execution is unscored.

| ID | World | Checked observation at seed 167 |
|---|---|---|
| 001 | ACQUIRE | All four slots identified from examples and applied to fresh values |
| 002 | REUSE | The same correct answer took one trial with the prior and four without |
| 003 | PROMOTE | All four combinations of execution permission and discovery eligibility behaved independently |
| 004 | INHERIT | With one trial and equal initial outputs, only the promoted arm acquired the next answer. Learn repeated both histories exactly |
| 005 | INTERFERE | Replacing a specialist gained 11 cases and lost five |
| 006 | RETAIN | A supplied context switch retained all five old hits while acquiring 11 |
| 007 | RECONSIDER | A stale first offer failed. Trying the next candidate recovered the answer |
| 008 | IDENTITY | Two sources each holding 7 gave separate results of 12 and 7 after one edit |
| 009 | REFERENCE | Redirecting the selected uses restored both to 7. A subsequent edit of the original source affected neither |
| 010 | PRESERVE | Four witness totals matched the full 18-event log on all 400 futures. A single total failed on 77 |
| 011 | REPLAY | Reopening partial knowledge and continuing reproduced the commit. A different continuation acquired another rule |
| 012 | TRANSFER | Four selectors trained on flat examples routed 4,096 new occurrences on a graph of depth 17 |

The [reference test](worlds/reference.rs) chooses the occurrence before reading its value. A separate oracle propagates terminal identities while generating the graph. It checks every endpoint after a change, redirection, second edit and reopening the original. The vocabulary, routing operation and graph evaluator are supplied. This tests reuse on new structure within a fixed grammar. The [preservation test](worlds/history.rs) covers the 16 possible witness withdrawal sets crossed with 25 signed amounts of new evidence. Its conclusion is bounded by those operations.

To change the reference graph, pass a seed and 8 to 100,000 selector occurrences. The larger example below exercised 400,000 edges at depth 24.

```sh
cargo run --manifest-path experiments/learn/Cargo.toml --offline --locked --release --bin native -- science 991 100000
```

## Cost baseline

The [runner](benchmark.py) supports macOS and Linux. These are medians of five release runs per scale on one Apple silicon Mac with Rust 1.98. The raw report retains each process measurement. Short timings are sensitive to scheduling and cache effects.

| Work or median cost | Small | Medium | Large |
|---|---:|---:|---:|
| Observations and matched cases | 1,000 | 100,000 | 1,000,000 |
| Acquired selector instances | 10 | 1,000 | 100,000 |
| In-memory learning revisions | 10 | 1,000 | 10,000 |
| One-lesson intervention plans | 10 | 1,000 | 100,000 |
| Fixture fit, million observations/s | 480 | 1,122 | 705 |
| Learn integer qualification, million pairs/s | 8.26 | 7.35 | 6.71 |
| Learn real qualification, million pairs/s | 8.37 | 7.28 | 6.65 |
| Withhold alone, µs | 0.046 | 0.036 | 0.037 |
| Two direct sessions, µs | 6.08 | 5.84 | 6.15 |
| Four direct sessions, µs | 11.66 | 11.80 | 12.28 |
| Learn compare, four sessions and checks, µs | 15.42 | 15.37 | 15.95 |
| Additional coordination cost, µs | 3.75 | 3.52 | 3.69 |
| In-memory update, µs | 6.18 | 8.76 | 13.69 |
| Checkpoint bytes per selector | 5,021 | 86.29 | 35.33 |
| Verified process reopen, ms | 0.89 | 1.01 | 3.05 |
| Continuation, µs | 16.38 | 30.04 | 34.04 |
| Peak whole-worker RSS, MiB | 4.81 | 23.17 | 229.28 |

- **Acquisition.** The timed loop intersects four-bit masks on prepared rows. The rules have separate identities but only four possible behaviours. This rate excludes generating the evidence and writing Core records.
- **Qualification.** Prebuilt IDs and scores go through both public scoring functions. Checks include ordering, uniqueness and aligned coverage. Memory covers the entire worker, including input arrays.
- **Intervention.** The [cost harness](worlds/costs.rs) times omission on prepared sessions, two direct adapter sessions, four direct sessions, then the full comparison. It rotates the last three measurements across batches. The paired four-minus-two difference estimates repeated execution. Compare minus four direct sessions estimates coordination, validation, scoring and differences in trace lifetimes. Each difference is computed before taking medians.
- **Storage.** The runner measures the packed initial Core repository, including fixed file overhead, after closing the writer. A second process opens the exact commit, verifies it and prepares the same next commit. Reopen excludes process startup. Continuation excludes publication. An independent sequence of in-memory edits reports encoded segment bytes and checks the entire final graph. These measurements exclude a durable write per edit and any guarantee about power loss.
