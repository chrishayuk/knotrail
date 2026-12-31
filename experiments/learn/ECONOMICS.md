# LEARN-BENCH-013 · Total cost of inheritance

## Protocol fixed before timing

Repeat the unchanged cumulative experiment across its 16 deterministic seeds and eight stages. Preserve all five controls. Add a sixth, fresh search without the 48-candidate cap, stopping on the first certificate. Check the extra control against the exhaustive trajectory’s first-certificate costs, winning programmes and held results on all 128 attempts. Never filter out failures.

The primary comparison is the median paired **process CPU time per newly certified, held-exact target capability**, inherited divided by uncapped fresh, during learning alone. The denominator comes from separate deterministic replay of the same attempts. Both arms have access to the identical finite catalogue and can fail. Also report the bounded-empty ratio, every raw batch, the wall-clock ratio and all other controls. A ratio below one favours inheritance. Computational cost and the number of successful capabilities are separate results. No speed threshold gates correctness.

One batch includes every target history from creation to disposal. Charge all catalogue generation, evidence construction, prior retrieval, ranking, sorting, compilation, counterexample caching, teacher checks, actual execution, publication and programme retention. Unrelated also constructs all eight stages of its independent donor on every history, including its unused final stage. Exclude donor successes from the normalisation denominator. A second mode adds complete before-and-after held evaluation and Learn qualification for each stage, including donors. Measure held wall time directly inside this mode. Record donor wall time inclusive of any donor qualification. Both are subsets of the total. Never add overlapping timers.

Use offline locked Rust 1.88 release binaries, one thread per process. Run one unmeasured warm-up batch per cell. The recorded study uses 24 identical batches per process. A balanced twelve-row Williams design rotates the twelve combinations of arm and measurement mode through each position and balances preceding treatments within rows. Each sample is a fresh process. Pair samples by row. Record process elapsed time, user and system CPU time, peak resident bytes, and inner batch elapsed time. Process costs include startup, exit and one compact result; compilation, independent checking and report generation stay outside. Peak memory covers one complete process and is never divided by the batch count. No timing loop runs automatically during tests.

## Result on arm64 macOS 27.0.1

**Inheritance reduced candidate evaluations from 15,953 to 771 but used 2.323 times the process CPU per successful acquisition** compared with fresh first success. The ratios ranged from 1.946 to 2.435 in the 12 matched rows. The wall-time ratio was 2.155. Both arms certified and independently passed all 128 target attempts. Fresh was faster in all 12 pairs.

The inherited ranker generated the whole catalogue in every stage. It scored 31,744 entries across stages with a non-empty prior, making 272,000 checks of prior entries plus 1,630 checks when linking candidates. This implementation does a lot of work before evaluating its first proposal. An experiment isolating those scans would be needed to identify their individual time cost.

### All work in one batch

| Strategy | Certified and exact / 128 | Candidates | Trials in failed searches | Teacher queries | Reports revealed | Witness reads | Search primitive executions | Prior checks for ranking |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Empty | 58 | 4,464 | 3,360 | 312 | 306 | 1,836 | 11,320 | 0 |
| Inherited | 128 | 771 | 0 | 275 | 189 | 3,024 | 5,199 | 272,000 |
| Shuffled | 59 | 4,519 | 3,312 | 315 | 310 | 1,975 | 11,625 | 156,916 |
| Unrelated with donor | 33 | 6,086 | 4,560 | 559 | 506 | 4,198 | 17,546 | 544,000 |
| Exhaustive | 128 | 31,872 | 0 | 474 | 410 | 3,606 | 73,817 | 0 |
| Fresh first success | 128 | 15,953 | 0 | 419 | 343 | 3,389 | 38,689 | 0 |

Failures mean no training certificate by the end of the search. None of the certified winners failed their stage’s held panel in these fixtures. Empty could still execute 61 target capabilities because three recovery attempts inherited an unchanged active route despite failing discovery. They are excluded from the denominator. Unrelated includes 755 donor candidate trials, 283 donor queries and 5,261 donor primitive executions. A query either closes with a certificate or returns a new counterexample. Reading witnesses inside the teacher costs work even when no witness is handed to the learner.

### Fresh-process measurements

Medians across 12 processes per cell. CPU and elapsed times are per complete batch of 16 histories. Held measures the internal wall time of constructing both ordered assessments, executing the current routes and calling Learn qualification. Peak resident memory is a process high-water mark. CPU per success includes work on failed attempts.

| Strategy | Learning CPU ms | Learning wall ms | CPU µs per success | Learning peak MiB | With assessment CPU ms | With assessment wall ms | Held ms | With assessment peak MiB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Empty | 0.232 | 0.284 | 3.99 | 2.20 | 2.120 | 2.177 | 1.869 | 2.45 |
| Inherited | 0.697 | 0.750 | 5.45 | 2.42 | 2.487 | 2.537 | 1.785 | 2.66 |
| Shuffled | 0.691 | 0.747 | 11.72 | 2.42 | 2.434 | 2.492 | 1.743 | 2.64 |
| Unrelated with donor | 1.308 | 1.360 | 39.62 | 2.42 | 4.989 | 5.042 | 3.605 | 2.67 |
| Exhaustive | 0.457 | 0.512 | 3.57 | 2.20 | 2.464 | 2.520 | 1.984 | 2.45 |
| Fresh first success | 0.329 | 0.377 | 2.57 | 2.20 | 2.347 | 2.407 | 1.995 | 2.45 |

The donor construction timer measured 0.602 ms for learning and 2.478 ms with assessment. This includes creation of the complete donor library up to handoff. Its eventual disposal is in the enclosing process time. Each target batch checks 9,728 ordered held pairs plus the same number for an unrelated donor.

With assessment, inherited CPU per success was **1.201 times** fresh. Against bounded empty, the ratio was **1.390 times** for learning alone and **0.568 times** including qualification. Paying similar repeated assessment costs over many fewer successes changes that comparison. Each ratio is calculated within row before taking the median. Dividing the table’s marginal medians answers a different question.

These small workloads quantify this build and machine. They include counters and timer overhead. Internal elapsed time excludes startup and JSON output, while process elapsed time includes both. The fresh loop specialises the no-memory path because the existing search API has no uncapped early-stop mode. Although its logical work is checked exactly, implementation and compiler effects can differ. Peak RSS includes the executable and allocator. It is not the size of learned state. Twelve timing repetitions represent repeated execution of the same fixtures. They add no new scientific histories. No operation weights are assumed and no standalone CPU cost for sorting, the teacher or the held probe is inferred.

## Reproduction

Run from `experiments/learn` with Python 3, Rust 1.88.0 and the cached locked dependencies.

```sh
cargo +1.88.0 test --offline --locked --release --bin economics
python3 -B economics.py > work.json
python3 -B economics.py --time > measured.json
```

Only the last command performs the timed experiment. It needs Linux or macOS for child-specific `wait4` counters. The default command checks the original five arms and donor stage by stage against [the existing cumulative study](CUMULATIVE.md), including evidence and output pins, acquired programmes, work, qualifications and failed decisions. It also verifies the fresh control against every exhaustive first success. The two modes use the same search code. Each timed process cross-checks its work totals with the deterministic replay.

In the JSON, `work` splits each arm into target, donor, inclusive and per-stage totals. `per_certified_exact` divides the inclusive counters by newly certified, held-exact **target** acquisitions. `samples` retains the execution order of all 144 measured processes. Each holds CPU seconds, elapsed nanoseconds and resident bytes before normalisation. `summary` reports batch medians and paired ratios. The original reference JSON digest was `643f050d63b106050ad22cdc2204f9b648cd24b6125326009daba3339c526c73`. The protocol above the result heading, including the preceding blank line, was frozen before measurement with SHA-256 `5d7404ded0efaac6e5e71297d5ef56cd370bac5a552c327de62810f17894a419`.
