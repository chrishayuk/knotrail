# Where the ten goals stand

[Roadmap](../roadmap.md#goals) · [Draft specification](specification.md) · [Conformance](conformance.md)

This page takes the condition of each goal from the roadmap and says what shows it today, what is missing and who works on it. It was written on 27 December 2026 against the v0.8 work in progress, which is not all merged yet.

- **Automatic** means that a test or the [check script](../scripts/check.sh) shows it at every change.
- **By hand** means that somebody ran it once and wrote down the result. The figures are quoted from the linked pages and were not repeated for this one.
- **Open** means a pull request or branch that is not part of this one. What it says about itself is quoted and was not checked here.

Work falls to three sides: the **engine**, which is this repository, an **independent review**, and **QLM**, the first consumer.

| Goal | Condition met? | What decides it next |
|---|---|---|
| [1](#goal-1-embedded-foundation) | Yes | Nothing |
| [2](#goal-2-faster-hashing-workbench-and-the-first-experiments) | Yes | Nothing |
| [3](#goal-3-storage-qualification-and-graph-evolution) | No | Power loss, and a graph larger than memory |
| [4](#goal-4-incremental-runtime) | No | An independent review, and a second consumer |
| [5](#goal-5-computational-substitution) | No | Evidence that covers later edits |
| [6](#goal-6-scale-and-native-persistence) | No | Merging the learner, and a run at 100 million |
| [7](#goal-7-wider-queries-and-algorithms) | Only by the tools of this repository | A consumer outside it |
| [8](#goal-8-other-languages-and-accelerators) | No | Merging the C boundary, and a real accelerator |
| [9](#goal-9-hardening-and-compatibility) | No | The storage faults, and files of more releases |
| [10](#goal-10-stable-specification) | No | A decision on compatibility |

## Goal 1: Embedded foundation

**Condition.** Released as a source preview.

**Evidence.** [v0.1.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.1.0) was released on 25 December 2026 as the first public engineering preview.

**Missing.** Nothing.

## Goal 2: Faster hashing, Workbench and the first experiments

**Condition.** Both crates are on crates.io.

**Evidence.** [knotrail](https://crates.io/crates/knotrail) and [knotrail-cli](https://crates.io/crates/knotrail-cli) are there. The newest version of both was 0.7.7 when this was written.

**Missing.** Nothing.

## Goal 3: Storage qualification and graph evolution

**Condition.** ordered2 passes its [qualification list](ordered2.md#before-this-can-replace-ordered1). ordered1 files still open.

| Evidence | How |
|---|---|
| Five of the nine points on the list are ticked | See the list |
| An independent reader gives the same verdict on forged histories | Automatic, in the [check script](../scripts/check-ordered2.py) |
| [A killed writer](../tests/ordered2_recovery.rs) leaves a complete history | Automatic with `System`. [By hand](ordered2.md#measurements) with `Device` |
| [Every revision of an ordered1 history](../tests/migrate.rs) comes back byte for byte | Automatic |
| ordered1 bytes [stay the same](../cli/tests/lifecycle.rs) and are still read | Automatic |
| [The acceptance test](../examples/branches.rs) of this goal | Automatic with 1,000 nodes. By hand with a million |
| [A mapped graph of 100 million nodes](ordered2.md#measurements) is read in place | By hand |
| [A graph of QLM](ordered2.md#a-trained-qlm-graph) keeps its behaviour through edits, a merge and compaction | By hand, with 56 operations |

| Missing | Who |
|---|---|
| Power loss on real devices. Nothing was tried | Engine |
| Edits, walks and recovery on a graph larger than memory. Only opening and reading rows was tried, by hand | Engine |
| The chunk size, measured on real graphs of QLM. The one that exists is too small to decide it | Engine and QLM |
| A target for scattered walks, agreed with consumers. On git's own history they are 1.8 times slower than ordered1 | Engine and QLM |

## Goal 4: Incremental runtime

**Condition.** The [acceptance test](../roadmap.md#goal-4-acceptance-test) passes under independent review, for more than one consumer on the same engine.

| Evidence | How |
|---|---|
| The four cases that the test must include, each [by itself](../tests/compute_changes.rs) | Automatic |
| Random histories of [changes](../tests/compute.rs), [waiting](../tests/defer.rs) and [learning](../tests/evolution.rs) equal a cold run and a plain recursion | Automatic |
| A panic in any call to the consumer leaves [a session](../tests/panics.rs) and [an evolution](../tests/evolution_panics.rs) as they were | Automatic |
| The [qualification suite](../qualify/tests/schedule.rs) on a building schedule, with mistakes of a consumer that it must notice | Automatic |
| [The whole sequence on a trained QLM model](compute.md#evidence), compared with QLM's own run after each step | By hand |
| [TinyStories](compute.md#on-a-real-model) at three sizes, bit for bit against a plain run | By hand |

| Missing | Who |
|---|---|
| A review of the acceptance test itself by somebody who did not write it | Independent review |
| QLM's own review, and QLM running on `compute`. Its main branch does not use it | QLM |
| A second consumer that goes through the whole sequence | Engine |
| Learning on a trained model | Engine and QLM |

## Goal 5: Computational substitution

**Condition.** A replaced region is accepted only with evidence that covers later edits and observations.

| Evidence | How |
|---|---|
| [Too little evidence publishes nothing](../tests/verdict.rs), one more tick makes it enough, and a later observation refutes it | Automatic |
| [A replacement that agreed and differs later](../tests/substitution.rs) is found and taken back without losing newer work | Automatic |
| A commit and its receipt are [published together or not at all](../tests/substitution.rs) | Automatic |
| [On a trained QLM model](substitution.md#evidence), 36 operations became 18, and of 308 removals that passed a short panel a longer one refuted 87 | By hand |

| Missing | Who |
|---|---|
| Evidence for later **edits**. `requalify` takes more observations or higher demands, on the two graphs of the receipt. No ready contract tries edits | Engine |
| A panel that continues a live session. Panels start from an empty history | Engine |
| A program or a smaller model in place of a neural part. A trial on TinyStories is being written and is not merged | Engine |

## Goal 6: Scale and native persistence

**Condition.** A consumer opens a model, learns, saves only what is new and goes on after a restart, without storage of its own. Costs are reported at 1, 10 and 100 million nodes.

| Evidence | How |
|---|---|
| [A later save writes only what is new](../tests/archive.rs), and [a killed process loses no saved tick](../tests/archive.rs) | Automatic |
| A learner that is killed while it saves, goes on and equals a reference without the engine | Open, [#67](https://github.com/chrishayuk/knotrail/pull/67). Its test runs with 2,000 occurrences |
| Costs of that learner with up to 10 million occurrences | Open, [#67](https://github.com/chrishayuk/knotrail/pull/67). By hand, from before [a tick on demand](../CHANGELOG.md) stopped costing the whole graph |
| Costs of [storage alone](ordered2.md#measurements) at 1 and 100 million nodes | By hand |
| Costs of [small changes](performance.md#one-small-change-in-a-graph-of-any-size) with up to 4.2 million operations | By hand |

| Missing | Who |
|---|---|
| The learner merged, and measured again on v0.8 | Engine |
| Any learning at 100 million nodes | Engine |
| A consumer that opens a real model. The learner is synthetic | Engine and QLM |

## Goal 7: Wider queries and algorithms

**Condition.** A consumer uses each one that is added.

| Evidence | How |
|---|---|
| [Bounded paths and a small Cypher subset](../tests/query.rs) for ordered1. The [CLI](../cli/src/main.rs) and [Workbench](../workbench/bridge/src/lib.rs) use them | Automatic |
| [What reaches what](ordered2.md#what-reaches-what) in an ordered2 graph, the shortest way and an order, [compared with plain searches](../tests/analysis.rs). The [CLI](../cli/tests/live.rs) uses each of the three | Automatic |

| Missing | Who |
|---|---|
| Pattern queries on ordered2. They work on ordered1 only. No consumer needs them yet | Engine |
| A consumer outside this repository | QLM, once it needs one |

The roadmap puts [what QLM needs first](../roadmap.md#first-the-qlm-foundation) before this goal.

## Goal 8: Other languages and accelerators

**Condition.** A consumer outside Rust runs the conformance fixture. Accelerated operations state their numerical contract.

| Evidence | How |
|---|---|
| Python reads the grid and the pinned ordered2 history through two C functions, builds that history again with the same digests, and runs the sequence of goal 4 on a small example | Open, [#61](https://github.com/chrishayuk/knotrail/pull/61) |
| A written contract for accelerated operations, tried with two ways to add numbers on the processor | Open, [#61](https://github.com/chrishayuk/knotrail/pull/61) |
| [A changed method runs only its own operations again](../tests/method.rs), and what follows from them | Automatic |

| Missing | Who |
|---|---|
| The C boundary merged | Engine |
| An operation on a real accelerator | Engine or a consumer |
| Windows | Engine |

## Goal 9: Hardening and compatibility

**Condition.** Exercise upgrades, fault injection and independent readers.

| Evidence | How |
|---|---|
| **Upgrades.** A [session saved by v0.7.7](../tests/saved_by.rs) continues with every result, and [receipts of v0.6.1](../tests/verdict.rs) keep their meaning | Automatic |
| **Upgrades.** The [bytes of an ordered2 history](../tests/pinned.rs) stay the same | Automatic |
| **Faults.** Killed processes in a [repository](../tests/ordered2_recovery.rs) and an [archive](../tests/archive.rs), [every changed byte of a segment](../tests/ordered2.rs), [panics](../tests/panics.rs) and [stops at every point](../tests/budget.rs) | Automatic |
| **Faults.** Storage that fails, is full, locked, damaged or lost | Open, on the branch `goal9/storage-faults`. It found six defects, which are being fixed |
| **Readers.** A [Python reader](../scripts/ordered2_reader.py) of ordered2 | Automatic |

| Missing | Who |
|---|---|
| The six defects fixed, and their tests merged | Engine |
| A repository file and saved sessions of more than one release | Engine |
| An independent reader of ordered1, and of the tables of repositories and archives | Engine or independent review |
| Power loss | Engine |

## Goal 10: Stable specification

**Condition.** Publish compatibility commitments backed by conformance fixtures.

| Evidence | How |
|---|---|
| A [draft specification](specification.md) that names the test behind each promise, or says that there is none | Written, not reviewed |
| Fixtures for [ordered1](../workbench/Fixtures/grid.ktr), [ordered2](../tests/data/ordered2-history.seg), a [saved session](../tests/data/saved-0.7.7.db) and one [output of the CLI](../cli/tests/data/live-status.json) | Automatic |

| Missing | Who |
|---|---|
| A decision on the [compatibility](specification.md#10-compatibility-policy) and [migration](specification.md#11-migration-policy) policies. Both are proposals | The owner of the project |
| Every row of the [conformance table](specification.md#13-conformance) that says partly or not yet | Engine |
| A review of the specification | Independent review |
