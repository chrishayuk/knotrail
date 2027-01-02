# Learn 0.2 engineering review

**0.2 stays frozen.** Its condition for going further was a positive result on a consumer. That was not met: [the binding line was closed](../../experiments/learn/bind/CLOSING.md) on 2 January 2027 with no consumer that it fits.

**Keep 0.2.0-alpha.1 experimental.** This review uses source `823afefb`, Core 0.10.2 and Rust 1.88 on macOS arm64. It adds examples and tests only. The library surface, Core and the released baseline are unchanged.

## Which equivalence was measured?

[The checked example](examples/equivalence.rs) compares each pair by exact equality of the reported quantity. Learn's `qualify` checks the ordered case identities and counts agreement, disagreement and missing observations. One counterexample establishes a difference. Agreement requires every expected pair. An incomplete panel with no counterexample yields unknown. A recorded refusal is an observed outcome. An unmeasured case cannot certify anything.

The example verifies the bytes of three original INVENT-004 receipts before reading them. It also checks that the retry and audit name the same caller pin and agree on answers and visits on the ten shared inputs. This is a receipt audit. It does not rerun the original search.

| Question | Scope and result |
|---|---|
| Present answers | On 49 caller inputs, the larger child budget and repaired implementation return 49 matching answers. The paired helper grid alone contains visit counts without paired answers, so the latter comparison stays unknown. |
| Per-case resources | The original and replacement helper each spend 490 visits across 49 grid entries. **42 of 49 paired costs differ.** The two caller variants with identical answers differ in visits on 36 inputs. |
| Actual downstream behaviour | The same bounded caller reaches 13 recorded child failures before repair. Each one consumes 96 visits in the failing call. All 13 become answers after repair. The other 36 caller outcomes agree. |
| Acquisition | A separate comparison in `matrix.json` examines six tasks with eight offers each. The number of fitted signatures differs on one of 48 offers under 415,824 versus 51,978 candidate allowances. This measures a change of allowance. It cannot identify a repair effect or establish identical acquired definitions from equal counts. |
| Historical correction and continuation | Unknown. No paired correction-and-resume test was supplied. A common caller pin and matching replay outputs leave this question open. |

The checked example deliberately leaves the questions separate. The resource pairs for the helper are identified by ordinal only. We cannot infer which actual child invocation they describe. No answer, sum of visits, signature count or graph digest substitutes for the other observations. A release API would require a second independent producer to validate the scope, case identity and measurement rules.

## Engineering measurements

[The timing example](examples/engineering.rs) uses one warmup to choose a batch size and reports 11 batches per operation. Times below are median elapsed microseconds per call on a shared host. Reproduce for local comparisons. Neither allocator cost in isolation nor peak resident memory was measured.

| Reachable acquisition records | Declared disjoint | Overlap at oldest origin |
|---:|---:|---:|
| 128 | 15.12 | 15.26 |
| 4,096 | 850.96 | 916.57 |

Each record has one origin. Its parents are the preceding record and the record at half its index, when present. The benchmark constructs the history outside the timer and checks the returned overlap set. The traversal covers shared ancestry in both conditions.

| Candidates × probes × outcomes per probe | Build and drop index | Start and scan all distinctions | Start, observe once and count survivors |
|---|---:|---:|---:|
| 64 × 16 × 4 | 5.61 | 0.16 | 0.045 |
| 512 × 128 × 8 | 301.80 | 2.89 | 0.240 |
| 512 × 128 × 256 | 3,758.08 | 128.57 | 0.249 |
| 4,096 × 64 × 16 | 1,503.17 | 14.30 | 1.660 |

Every probe has balanced outcome frequencies. The benchmark checks the closed-form disagreement count and survivor count before timing. Panel construction and hashing are excluded. At fixed 512 × 128, 32 times as many outcomes raised median build cost about 12 times and distinction scan cost about 44 times. A mask takes one word per 64 candidates for each distinct outcome in each column. The 8,388,608-word limit bounds mask payload at 64 MiB. The table, maps, allocations and callers' copies add memory.

## Review findings and remaining gates

* **Keep identities attached to measurements.** A consumer can construct `Definition` directly. Prefer `Definition::at` on a verified Core graph. A repeated node number across commits can name different computations. The [boundary tests](tests/preview.rs) also check duplicate origins, incomplete ancestry, stale updates and large equal-output panels.
* **Keep transient indexes disposable.** The caller supplies the panel pin. It must cover candidate identities and order, semantics, permitted probes and prices. Reusing a pin after changing its meaning defeats the stale check. Prior observations are supplied free of charge, so a producer must justify their origins and authority. A supported unanimous output can still leave 4,096 candidate identities unresolved.
* **Do not collapse permissions, use and impact.** The evidence audit checks reported grant and invocation relationships. Completeness, hidden reads, stable origin IDs across folds, population identity and the causal design remain producer responsibilities. A disjoint declaration is conditional on those inputs.
* **Before stabilisation**, check these contracts with independent consumers, including both continuation and correction under changed evidence. Require negative controls for omitted dependencies, stale bindings and budget changes. Keep policy, scoring, promotion and probe choice in consumers.
* **Before release**, repeat the published 0.1 baseline and independent consumer comparisons against a clean candidate, measure peak memory near the index limit and high-cardinality cases, then verify a clean package, documentation, supported toolchains and release CI. Review the scope and packaging of the receipt-specific example. No publication was attempted.

## Reproduce

From `crates/knotrail-learn`, with dependencies cached, run the checks below. The final command needs the directory containing the original `retry.json`, `audit.json` and `matrix.json`. The normal build and tests require no external data.

```sh
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo +1.88.0 test --offline --locked --all-targets
cargo +1.88.0 test --offline --locked --doc
RUSTDOCFLAGS="-D warnings" cargo +1.88.0 doc --offline --locked --no-deps
cargo +1.88.0 run --offline --locked --release --example engineering
cargo +1.88.0 run --offline --locked --release --example equivalence -- "$INVENT004_RESULTS"
```

Formatting, stable Clippy, 18 integration tests, one example test, two documentation tests and the documentation build passed. An offline local package made with `--allow-dirty` passed verification. Its extracted copy repeated the 19 non-documentation tests and the same receipt audit.
