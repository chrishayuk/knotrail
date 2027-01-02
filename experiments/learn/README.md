# Qualifying the Learn crate

The [library and public API](../../crates/knotrail-learn/README.md) live in a standalone Cargo package inside this repository. This directory is a non-publishable test consumer. Core's workspace and default dependency tree stay independent. The only production implementation of Learn is under `crates/knotrail-learn`.

## Package checks

From the repository root, cache both dependency sets once and run the checks.

```sh
cargo fetch --locked --manifest-path crates/knotrail-learn/Cargo.toml
cargo fetch --locked --manifest-path experiments/learn/Cargo.toml
scripts/check-learn.sh
```

CI uses the same offline checks. They exercise the public crate, build the consumer, run the example and documentation tests, check dependency direction and package the library. Release the crate independently from its own directory. For a clean release checkout use `cargo publish --locked --dry-run` to check registry readiness. No CI step publishes either crate.

## Independent benchmarks

The [twelve generated worlds](BENCHMARKS.md) and [eight-stage cumulative experiment](CUMULATIVE.md) require only the two locked packages above. Run these commands from the repository root after caching dependencies.

```sh
scripts/bench-learn.sh
python3 experiments/learn/benchmark.py --scale all --repeat 5
```

The first command repeats the deterministic scientific reports in Linux and macOS CI. The second measures local costs without fixed timing thresholds. The [seven historical checks](HISTORICAL.md), generated histories and fresh-process continuation test run in `scripts/check-learn.sh`. Consumer integration is a separate qualification step.

## Research qualification

Run `python3 -B experiments/learn/qualify.py` with Python 3.12, NumPy, shasum, Rust and the cached dependencies of the research snapshots. The optional argument is a directory containing `knotrail-learn-arch-006`, `knotrail-learn-arch-007` and `knotrail-learn-arch-008`. By default the check looks beside this repository. These independent inputs include platform-specific Zero executables and local datasets. They are excluded from the published crate and ordinary CI.

The runner unpacks the Cargo archive into a temporary directory, builds the consumer against that copy, and checks the following independent references.

| Study | Required observations |
|---|---|
| ARCH-006 Zero VIII | History 9, root 296. Control +1, withheld −1. Exact traces in all four processes except elapsed times. |
| ARCH-006 ORGANISE | INVENT stream 10, task 1211012. Control 136 correct, withheld 136 abstentions. Zero paired scores and 136 lost coverage. |
| ARCH-007 QLM | Reopen 12 native model databases. Check 72 score panels and 216 paired comparisons. Full search and inherited single-offer priority give identical scores on 30,287 targets at 10,000 stories. |
| ARCH-008 QLM | Reopen 7 databases. Check 46 panels including the winner guard and 64 paired comparisons. Four-address perplexity 13.10033 and guarded perplexity 13.10974 on the primary panel. |

Zero and ORGANISE use the same Rust comparison code with the original producer adapters. The historical Zero graph predates the Core storage change. Only the frozen ARCH-006 input probe uses 0.8.0, in a separate process. The library has no legacy dependency, reader or fallback.

For QLM, the producer's own checks first validate saved training, evidence, decisions, independent repetitions and reports. The Rust consumer then opens each pinned model with Core 0.10.2 and Learn, verifies ordered score receipts and recomputes comparisons. The top prediction is scored as a win only for full credit. Counts must be exact. Floating totals use relative tolerance 1e-10 or absolute tolerance 1e-8 for summation order.

Run `python3 -B experiments/learn/paired.py` for fresh ARCH-007 training through the packaged coordinator. It is pinned to Learn 0.1.0 on Knotrail 0.10.2 with the study's snapshot beside the repository. At any other revision it says so and stops with status 2, which is not a failure. The script verifies the original archive, creates a private copy of the research consumer and replaces its embedded coordinator import with the unpacked crate. It checks the locked third-party dependencies and compares all four runs against the archived paired receipts. The target is the previous offer order, with two candidates per stage in both arms. The research adapter can withhold this priority while keeping the starting predictions fixed. Production Foundation receives no new operations.

For full retraining, copy each ARCH-007 and ARCH-008 directory into a fresh writable scratch directory. Run `python3 -B replay.py /absolute/unused/output-directory` inside each copy, with a separate output directory per study. These producer scripts regenerate the comparison tables and require equality with the archived tables. They can take many minutes and require free disk space for SQLite models. Use copies because SQLite may create side files during reads.

## Local qualification on 30 December 2026

The experimental 0.1.0 package passed 11 integration tests and one documentation test on Rust 1.88 and 1.98. The extracted crate reproduced both ARCH-006 fixtures and matched all 280 archived QLM comparisons. The scripts pin the three input manifests and check the producer files against them.

ARCH-007's four fresh runs through the packaged coordinator matched all 45 reference files. Withholding the previous offer order improved 243 strict predictions, degraded 847 and left 29,197 unchanged. Both arms reproduced the original pins and ordered output receipts. This establishes parity for this intervention. It does not establish production overhead or justify generalising the priority policy.

Independent producer retraining also reproduced the ARCH-007 and ARCH-008 score and comparison tables byte for byte, plus the ARCH-008 table for 3,024 controlled episodes. A separate test applied the Learn changes to the local Core 0.10.2 snapshot `b8ab5e1a`. The library tests passed with that source as well as the registry package. Core passed 71 tests with default features disabled.

The registry dry run stopped before upload. Run qualification again on a clean release commit because Cargo embeds checkout metadata in the archive.

## Fixture provenance and retirement

The historical repository ended at `0a2c461661e97c3f0f7afa3db5650ea9bf9783d1`. The independent local Git bundle `knotrail-learn-archive-0a2c461.bundle` includes that history on main and 1,457 original evidence files on archive-evidence. Its SHA-256 is `ddf86aeb09476e65e1d8c033b19fd07e3876a41177f60ddd83694cc44b5946aa`. The archive and the reversible retired checkout are local preservation copies. Neither is a dependency.

```sh
git clone -b archive-evidence knotrail-learn-archive-0a2c461.bundle historical
cd historical
git fsck --full
shasum -a 256 -c SHA256SUMS
```

See REPRODUCE.md in that clone for all seven programmes. The bundled `reuse.json` test is the clean condition, seed 1 and m=16 from `evidence/v09/reuse/final/new.tsv`. For empty, experienced and irrelevant libraries, store the ordered task ID and negative evaluation count when found, otherwise null. The two other test fixtures are the unmodified ARCH-006 plans. The library contains no historical learner implementation.

The [BENCH-013 through 020 follow-up](EXTENDED.md) covers computational cost, long histories, selective references and an offline interactive replay.

[Indexed discovery and promotion](DISCOVERY-RESULTS.md) covers BENCH-021 through 028, cold reference replay and the paired thousand-stage follow-up.

[Unseen compositions and scaling](NOVEL-RESULTS.md) covers BENCH-029 through 036, including the matched direct-join control and consumer replay.

[Active acquisition and the cost of evidence](VOCABULARY-RESULTS.md) covers BENCH-037 through 044, including optimal fresh questions, a batched index and a depth-balanced withdrawal control.

## Cross-project research

The [BENCH-045 through BENCH-060 evidence review and plan](campaign/README.md) includes an offline replay with no consumer repositories.

The [BENCH-045–060 development results](inquiry/README.md) cover active investigation, cold reconsideration, independent challenges and three cross-domain fixtures.

[INVENT and contextual computational authority](invent/README.md) adds BENCH-061–076 development experiments, including arithmetic synthesis, multi-step investigation and private local cross-domain replay.
