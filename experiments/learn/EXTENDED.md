# Learn research · BENCH-013 to BENCH-020

**An acquired rule can remain useful while its place in the discovery order becomes expensive.** In the fresh 100-stage runs, inherited search solved 140 of the first 160 tasks and only 21 of the last 160. A smaller promotion set helped this curriculum, yet also made old solutions harder to recover.

These are studies of specific learners in the unpublished qualification package. The released crate supplies comparison, qualification and reopening facilities. All search, teaching, ranking and interpretation choices belong to the experiments. No consumer repository or data is required.

## BENCH-013 · What did the saving cost?

The [cost study](ECONOMICS.md) replays the original **eight** stages. Uncapped fresh search stops on its first certificate and matches the corresponding first success in exhaustive search. It and the inherited learner each passed 128/128. Inheritance cut candidate trials from 15,953 to 771 but made 272,000 prior checks for ranking. Median paired CPU time per success was **2.323×** fresh during learning and **1.201×** including held assessment. These are [one machine's timings](reports/extended/economics.json) with 12 matched rows. They do not establish the cost of any individual operation or of a hundred stages.

## BENCH-016 · A hundred successive stages

Each of 16 seeds per panel gives ten blocks of ten stages. Each block starts with a composition, then eight conditional extensions, then a repeat of its first extension. An acquisition requires a new certificate and all 16 held answers correct. Each bounded attempt has 48 candidate evaluations. The cap excludes ordering, donor construction and assessment. The exhaustive reference enumerates the finite catalogue.

| Independent trajectory | Initial / 1,600 | Fresh / 1,600 | Fresh first exposures / 1,440 | Fresh repeats / 160 | Fresh trials | Fresh ranking checks |
|---|---:|---:|---:|---:|---:|---:|
| Empty | 252 | 247 | 235 | 12 | 70,620 | 0 |
| Inherited | 980 | 978 | 879 | 99 | 53,329 | 53,885,614 |
| Shuffled priorities | 235 | 275 | 261 | 14 | 70,365 | 13,413,206 |
| Unrelated | 165 | 152 | 148 | 4 | 73,546 | 53,551,505 |
| Exhaustive | 1,600 | 1,600 | 1,440 | 160 | 747,520 | 0 |
| Recent 16 | 1,254 | 1,264 | 1,132 | 132 | 35,041 | 21,138,027 |

See the [original design](HORIZON.md) and [counts by block](reports/extended/horizon.json). Each trajectory accumulates its own actual acquisitions. Recent 16 limits discovery eligibility while preserving the full execution archive. Work columns cover target searches, including failures. Raw reports retain separate donor and assessment costs.

### Same starting history

The decline on seeds 1–16 prompted a [follow-up](FOLLOWUP.md) on seeds 17–32. Before each decision, fork the full inherited history and vary which entries are available for ranking and linking. Only the full arm changes the next starting history. The full fork reproduces the complete original decision at each stage.

| Eligible library | Exact / 1,600 | Gains vs full | Losses vs full | Last ten / 160 | Crowded novel cases / 118 |
|---|---:|---:|---:|---:|---:|
| Full | 978 | 0 | 0 | 21 | 0 |
| Recent 16 | 1,238 | 260 | 0 | 94 | 58 |
| Sampled 16, restored to temporal order | 809 | 106 | 275 | 48 | 26 |
| Empty | 247 | 47 | 778 | 23 | 11 |

In 118 late cases, at least 48 distinct previously certified rules of the requested form ranked ahead of every new proposal, and the requested rule was absent. That consumed the entire budget. Random thinning recovered some cases but lost many elsewhere. The fork result of 1,238 differs from 1,264 because the latter lets the recent learner build its own history. Repeated stages within a seed are related. These counts give no population guarantee.

## BENCH-014, 015 and 020 · Controlled challenges

Pool both panels for 32 prepared histories per condition. The setup cost of 1,427,456 exhaustive candidate trials is separate from test attempts.

* **Misleading inheritance.** Keep the library size fixed. With 0 through 40 misleading branches in increments of eight, all 32 extensions passed at every level. At 48, none passed. The base composition was still available.
* **Changed requirements.** Extending the old composition passed 32/32. Changing one or both of its operands passed 0/32 each. Fresh search scored 6, 5 and 2 respectively. Exhaustive search scored 32 in each condition.
* **Delayed recovery.** With 1 or 8 intervening branches, full and recent each recovered 32/32. At 24, full recovered 32 and recent only 5. At 48 and 80, full recovered zero and recent 5 each time. Direct execution of the old rule passed all 32 at every delay. Explicitly promoting that known rule to the front restored 32/32 each time. The diagnostic supplies the answer's identity. It leaves automatic retrieval open.

## BENCH-019 · Competing revisions

With one active route, full inheritance answered the prior task exactly on 977 of 1,584 transitions before the next decision and 61 afterwards on fresh seeds. At the end, that route answered 16/1,440 distinct tasks. Providing the right archive key raised this to 881/1,440, or 1,135/1,440 for Recent 16. This upper control assumes a correct key. Loss of active access alone gives no evidence of erasure.

## BENCH-017 and 018 · Selective references

[Selective binding](SELECTIVE.md) recovered 480/480 ordered paths on flat graphs and 384/384 apiece on unseen nested and diamond graphs. Fixed slots yielded 360 correct flat outputs but only 264 correct paths. The grammar, operations and graph shapes were supplied. Ambiguous and contradictory training cues were tested separately for abstention. This supports testing reference identity independently from answer value. It leaves structural invention and independent consumer validation open.

## Offline reproduction

From this directory with locked dependencies cached, Rust 1.88 and Python 3.10+ installed, run the following. The Python summariser checks the three byte-level hashes before generating an interactive local replay. Timing is opt-in per the cost study.

```sh
mkdir -p target
cargo +1.88.0 test --release --offline --locked
cargo +1.88.0 run --release --offline --locked --bin horizon > target/horizon.json
cargo +1.88.0 run --release --offline --locked --bin horizon -- confirm > target/confirm.json
cargo +1.88.0 run --release --offline --locked --bin selective > target/selective.json
python3 -B horizon.py > target/summary.json
cmp target/summary.json reports/extended/horizon.json
python3 -B economics.py > target/work.json
```

Open `target/race.html` locally. It replays the six autonomous strategies for any one seed. The timeline displays successful and failed stages, counts of inspected entries and candidate trials, certified programs and their recorded parent stages. Individual rejected candidate identities were not recorded. Playback speed is illustrative. The Rust reports retain the separate paired comparisons.
