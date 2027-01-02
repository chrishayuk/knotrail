# Cumulative acquisition in eight stages

**In this constructed curriculum, inherited search found a correct executable at all 128 stage opportunities. Empty discovery earned 58 certificates.** Inheritance reduced the number of candidates tested but increased the work of ranking them. These data do not establish a speedup.

From `experiments/learn`, run

```sh
cargo +1.88.0 test --bin cumulative --locked --offline
cargo +1.88.0 run --release --bin cumulative --locked --offline > cumulative.json
```

The Rust binary uses the existing experiment manifest, local Learn API and pinned Core dependency. There are no external applications, data files or services. Two independent Rust 1.88 runs produced identical JSON, including the final newline, with SHA-256 `643f050d63b106050ad22cdc2204f9b648cd24b6125326009daba3339c526c73`. There are no timings in the receipt.

## World and learner

Each seed from 1 through 16 defines eight public permutations of 16 colours. A hidden curriculum selects four distinct maps A, B, C and D. A candidate is an executable map, conditional, ordered composition or recursive tree fold. The following constructors are supplied by the investigator. The learner searches for their operands. It sees the public vocabulary and the current constructor, with no hidden operand IDs or assessment rows.

| Stage | Required behaviour | Candidates |
|---|---|---:|
| 1. Identify | Apply A to a tile | 8 |
| 2. Select | Choose A or B according to a flag | 64 |
| 3. Compose | Apply A followed by B | 64 |
| 4. Reuse | Choose the composition or C according to the flag | 512 |
| 5. Adapt | Replace C with D on that route | 512 |
| 6. Recover | Restore the earlier C behaviour | 512 |
| 7. Resolve conflict | Apply B followed by C with one wrong witness among three, rotating the dissenter | 64 |
| 8. Generalise | Select one of four binary joins, then apply a learned two-map composition at each internal node | 256 |

The first seven stages teach eight colours under both flags and assess the other eight under both flags. At stage 8 the 24 teaching inputs have one internal node. All 48 assessment inputs have unseen shapes, split equally among left-nested, right-nested and balanced trees. The recursive evaluator, binary joins and majority rule are supplied. The learner does not discover recursion or infer a trust policy.

The teacher uses direct formulas independent of the candidate interpreter. A learner tests a proposal against cached counterexamples first. If it survives, the teacher scans the ordered lesson and returns either the first new disproof with its witness reports or a certificate of agreement on the complete training lesson. No held result informs publication. A certificate activates that program. Failure to find one leaves execution unchanged. Later searches may invoke the actual previously learned program through an immutable reference, including at every internal tree node. All executed primitive maps and binary joins are charged even through references.

## Controls

Every history has the same teaching and held panels and seeded base order across arms. Each bounded arm can test at most 48 candidates per stage, or the entire smaller catalogue. The bound counts **evaluations**, independent of ordering work. The four bounded arms run their own cumulative histories.

- **Empty discovery** starts each search without promoted knowledge. Its earlier executable routes remain available for retention tests.
- **Inherited** promotes prior certificates, including superseded programs. It ranks exact prior programs by recency, then candidates with an acquired composition, then those requiring fewer distinct unfamiliar maps. Ties keep the base order.
- **Shuffled** permutes the inherited priority keys among proposals. It preserves the current priority multiset and valid executable links. Its preceding acquisitions may differ from those of inherited.
- **Unrelated** takes only earlier-stage certificates of a separate inherited donor using the complementary four maps. It shares the vocabulary and constructor sequence. Donor work is in `fixtures[].donor` and excluded from target search costs.
- **Exhaustive** evaluates the entire catalogue in empty-discovery order and publishes the first certified candidate even if others qualify. It records both cost to first certificate and full enumeration cost. It never chooses with test labels.

## Observations

Cells count histories with a perfect current held panel out of 16. This is evaluated after the attempt, so a correct surviving route can count even when search fails.

| Stage | Empty | Inherited | Shuffled | Unrelated | Exhaustive |
|---|---:|---:|---:|---:|---:|
| Identify | 16 | 16 | 16 | 16 | 16 |
| Select | 10 | 16 | 8 | 5 | 16 |
| Compose | 14 | 16 | 13 | 12 | 16 |
| Reuse | 3 | 16 | 1 | 0 | 16 |
| Adapt | 2 | 16 | 3 | 0 | 16 |
| Recover | 4 | 16 | 0 | 0 | 16 |
| Conflict | 10 | 16 | 13 | 0 | 16 |
| Generalise | 2 | 16 | 5 | 0 | 16 |

During recovery, only one empty search found a certificate. Three additional histories still had the correct earlier program because adaptation failed. The output separates current `exact` counts from `newly_certified_exact`.

| All attempts | Certificates | Candidates tested | Teacher queries | Witness reports returned | Teacher witness reads | Primitive executions | Prior checks for ranking |
|---|---:|---:|---:|---:|---:|---:|---:|
| Empty | 58 | 4,464 | 312 | 306 | 1,836 | 11,320 | 0 |
| Inherited | 128 | 771 | 275 | 189 | 3,024 | 5,199 | 272,000 |
| Shuffled | 59 | 4,519 | 315 | 310 | 1,975 | 11,625 | 156,916 |
| Unrelated | 33 | 5,331 | 276 | 311 | 1,126 | 12,285 | 272,000 |
| Exhaustive | 128 | 31,872 | 474 | 410 | 3,606 | 73,817 | 0 |

On the 58 matched opportunities where both empty and inherited earned certificates, inherited tested **303 vs 1,104 candidates** and needed **120 vs 154 teacher queries**. Conditioning on joint success excludes the difficult missed cases. The all-attempt table includes failed searches. The simple ranker scans the small library while scoring every catalogue member. Its source comparisons, teacher inspections, cached observations and candidate executions have different costs. Sorting, allocation and CPU time are outside these counts. A teacher may read many witnesses to certify a proposal while exposing only the certificate to the learner.

### Retention

Each stage re-executes every contract seen so far against the active routes before and after publishing the accepted candidate. Stages 4–6 deliberately share one mutable route. All other routes are independent. In every inherited history adaptation lost the earlier perfect stage-4 contract. Recovery lost stage 5 and regained stage 4. The old programs remained in the archive. Stages 4 and 6 test identical behaviour, so counting their two successes does not imply two distinct capabilities. All unaffected perfect contracts survived by construction.

## Reading the receipt

`summary` has one entry per arm and stage. `both_certified_vs_empty` arrays are ordered current arm then empty. `runs` has individual receipts, earlier eligible stages, parent stage, ordered counterexample IDs, actual work, cap and first-certificate work. Missing first-certificate cost means the attempt failed. `fixtures` pins each generated map table and ordered held panel. Re-execution regenerates the data from the seeds.

Learn’s public `qualify` compares identically ordered held observations before and after each change and against empty discovery. An unavailable route has no score. Each executed response scores one for correct and zero otherwise. `retained`, `gained` and `lost` are stage IDs meeting or losing exactness across the full panel. Unavailable routes cannot be exact. Core pins the ordered outputs, scores and lesson identities. Teaching queries are adaptive and can differ by arm. Only the held assessments are matched across all runs. The experiment keeps programs in memory and tests deterministic reconstruction, without a persistence claim.

These are small related fixtures deliberately rich in reusable structure. Exhaustion, interference and lack of improvement are measured outcomes. Test failures indicate broken accounting, invalid fixtures or irreproducibility. No positive inheritance threshold gates the tests.
