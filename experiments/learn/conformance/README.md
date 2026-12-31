# Published revision conformance

This independent Rust application consumes the experimental public Learn publication interface without modifying the alpha. It reopens a declared revision in another process. The interpreter sees exactly the original executable graph. The fixture's authority evidence is deliberately incomplete and overlaps the qualification evidence. Its diagnostic grant is specific to a test, and cannot establish statistical independence.

* Maths uses an actual freshly acquired INVENT-001 definition from the UNIFY curriculum. A pure callback invokes the closed-vocabulary producer using its original graph pin. Both comparison answers and the producer revision must match. The extra process is included in that callback's cost.
* A lexical suffix and a game move mask exercise two synthetic interpreters. They test scope and revision binding only. Neither exercises a production deployment. All three reject promotion and a mismatched runtime.
* Separate owner reports support the contract. Zero reported 16/16 two-writer activations with one winner and a stale loser, rejection of stale activation and rewind, and discarding results on mid-call revocation. Maths reported successful checks with an actual feedback-v1 pin and synthetic permissions, including a competing revocation. Historical reads remained possible. These independent observations are outside the local replay.

## Cost of the publication path

Single local Rust 1.88 release run. A fresh process opens a database and resolves the historical description before measuring full checked calls. Live binding then opens its own connection and reconstructs once. The verified session keeps an immutable Core store and checks freshness before and after every pure read. The live branch remains authoritative. Discarding a session and binding again has no effect on standing.

| Qualifications | Commits for qualifications | DB bytes | Publish ms | Full call median ms | Bind ms | Bound call median µs |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 1 | 126,976 | 10.35 | 0.50 | 1.11 | 10.54 |
| 1,000 | 1 | 745,472 | 14.85 | 4.84 | 5.75 | 10.42 |
| 10,000 | 10 | 7,168,000 | 75.62 | 58.90 | 60.20 | 10.50 |
| 100,000 | 100 | 78,479,360 | 758.18 | 643.64 | 977.98 | 12.25 |
| 1,000 | 1,000 | 12,914,688 | 66.90 | 46.83 | 48.45 | 10.83 |

Batches have up to 1,000 distinct scopes and repeat those scopes on later commits. The sequential case updates one scope at a time. These cases separate decision count and revision count. All use a shared small subject and a single evidence occurrence. Each full-call median uses five runs. Each bound-call median uses 101 runs. The callback performs a small mask intersection and validates the pin. Timings include neither learning a real game nor network service. The near-second setup cost, session memory, concurrency and rebinding frequency need workload-specific measurement. A 100,000-commit run was not performed.

reference.txt contains raw receipts. On create the columns after the label are count, maximum batch width, qualification construction plus writes in µs, publication in µs, closed database bytes, published head and executable revision. On bind_us_hot_ns they are binding in µs and min/median/max in ns. On read they are historical reconstruction in µs and full-call min/median/max in µs. The first three triples are Maths, lexical and game. Replay compares the two pins without imposing time or file-size thresholds. Use the combined runner to supply the synthetic INVENT teacher.
