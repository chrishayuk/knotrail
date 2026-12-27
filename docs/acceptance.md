# Where the ten goals stand

[Roadmap](../roadmap.md#goals) · [Draft specification](specification.md) · [Conformance](conformance.md)

This page takes the condition of each goal from the roadmap and says what shows it today, what is missing and who works on it. It was written on 27 December 2026 against v0.8.0, which was released on that day. Rows that name v0.9 or a pull request were added later on that day.

- **Automatic** means that CI shows it at every change, on Linux and on macOS: a test that `cargo test` runs, or a step of the [check script](../scripts/check.sh). Where it is a step of the script and no test, the row says so. A test that is ignored, or that needs files of its own, is not automatic, and the row says who runs it.
- **By hand** means that somebody ran it and wrote down the result. Unless the linked page gives the command and says how often it ran, it is one run whose output was not kept, and nobody else repeated it. The figures are quoted from the linked pages and were not repeated for this one.
- **Open** means a pull request or branch that is not part of this one. What it says about itself is quoted and was not checked here.

Work falls to three sides: the **engine**, which is this repository, an **independent review**, and **QLM**, the first consumer.

| Goal | Condition met? | What decides it next |
|---|---|---|
| [1](#goal-1-embedded-foundation) | Yes | Nothing |
| [2](#goal-2-faster-hashing-workbench-and-the-first-experiments) | Yes | Nothing |
| [3](#goal-3-storage-qualification-and-graph-evolution) | No | Power loss on real devices, and the chunk size on real graphs of QLM |
| [4](#goal-4-incremental-runtime) | No | An independent review, and a second consumer that goes through the whole test |
| [5](#goal-5-computational-substitution) | No | An independent review, and a new input that needs no new observation |
| [6](#goal-6-scale-and-native-persistence) | No | A consumer outside this repository, and an opening that does not go through the whole graph |
| [7](#goal-7-wider-queries-and-algorithms) | Only by the tools of this repository | A consumer outside it |
| [8](#goal-8-other-languages-and-accelerators) | Only its first half | A real accelerator |
| [9](#goal-9-hardening-and-compatibility) | No | The rest of the storage faults, and files of more releases |
| [10](#goal-10-stable-specification) | No | A decision on compatibility |

## What stands before v0.9

The [storage of v0.9](storage-0.9.md) is coming in part by part. **Main cannot be released in this state.** It refuses files that v0.8.0 wrote, by name and without touching them.

| Needed before a tag | State on 27 December 2026 |
|---|---|
| **A program that converts repositories of v0.4 to v0.8, and sessions saved in an archive,** with the result compared with what the old version reads | Half of it is in review as [#131](https://github.com/chrishayuk/knotrail/pull/131): [`knotrail-convert`](cli.md#files-of-earlier-versions) converts repositories, with the same branches and notes and every commit that a branch reaches. Its tests use [files that v0.4.2, v0.7.7 and v0.8.0 wrote](../convert/tests/repository.rs). A comparison with longer histories of four releases was made by hand, and a repository of about 60 steps from a program's normal work came through equal. **Missing:** nothing converts sessions, and the converter is not released. Until then, keep v0.8.0 for files that matter, and do not point a consumer at main |
| Graph and session saved together in one repository, and `Archive` removed | In review as [#118](https://github.com/chrishayuk/knotrail/pull/118). `Archive` is still there |
| Checkpoints that are verified and continue as if nothing had stopped | Begun as [#127](https://github.com/chrishayuk/knotrail/pull/127). Removing old evidence is designed and not built |
| **A check of the names of branches in a repository,** since the format changes only once | Not there, in v0.8.0 neither. The review changed single bits of a file with one commit. One of 321 changed the name of a branch, and audit accepted it. With the last byte of the file cut off, `main` was gone and audit accepted that as well. Commits and graphs are not concerned, they have their digests. Until then, keep the commit you trust outside the repository, as before |
| [The conditions](format-0.9-conditions.md) measured by the reviewer, against v0.8.0 | Measured for v0.8.0. For v0.9, at `8b860c3`: resuming with an index asks about no use of the graph, where v0.8.0 asks about 2.95 for each occurrence. A new session's first tick on demand asks about none, where v0.8.0 asks about 5.9 for each. Making the index costs more than half of the old resume. Opening still reads the whole pack. At `61863f6`, what was settled at a save read the same right after opening in all 476,074 reads of 600 continued histories. **C4, the first tick after a restart, is not met at `8b860c3`.** With 100,000 occurrences, a restart after tick 100 and results that come back from `Archive`, demanding the results of tick 101 asked about 1,216,898 uses, where a session that never stopped asks about 11,766. The author and the reviewer measured the same number. The tick after it costs the same as without a restart. Whether [#118](https://github.com/chrishayuk/knotrail/pull/118) removes this, since it brings results back as settled, has not been measured. Not measured for v0.9: C2, C3, C5, C7, C8, C10 and C11 |
| The command line and Workbench on ordered2, and ordered1 gone from the engine | The command line is in review as [#126](https://github.com/chrishayuk/knotrail/pull/126). Workbench and its bridge still read ordered1 |
| All tests on macOS at the commit that is released | By hand. CI gets no Mac most of the time |

## Goal 1: Embedded foundation

**Condition.** Released as a source preview.

**Evidence.** [v0.1.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.1.0) was released on 25 December 2026 as the first public engineering preview.

**Missing.** Nothing.

## Goal 2: Faster hashing, Workbench and the first experiments

**Condition.** Both crates are on crates.io.

**Evidence.** [knotrail](https://crates.io/crates/knotrail) and [knotrail-cli](https://crates.io/crates/knotrail-cli) are there, both as 0.8.0 since 27 December 2026.

**Missing.** Nothing.

## Goal 3: Storage qualification and graph evolution

**Condition.** ordered2 passes its [qualification list](ordered2.md#before-this-can-replace-ordered1). ordered1 files still open.

| Evidence | How |
|---|---|
| Six of the nine points on the list are ticked | See the list |
| An independent reader gives the same verdict on forged histories | Automatic, in the [check script](../scripts/check-ordered2.py) |
| [A killed writer](../tests/ordered2_recovery.rs) leaves a complete history | Automatic with `System`. [By hand](ordered2.md#measurements) with `Device` |
| [Seven defects](../tests/repository_faults.rs) in how a repository handled failed, lost and shared files are fixed. A [backup](../tests/repository_faults.rs) is complete or not there wherever the process stops | Automatic. Stopping at every step only on macOS with arm64 |
| [A simulated loss of power](../tests/power_loss.rs) after every call leaves the old or the new state. With `Durability::System` and a device that has a cache, the newest publications can be gone. It says nothing about real devices | Automatic, on macOS with arm64 |
| [Every revision of an ordered1 history](../tests/migrate.rs) comes back byte for byte | Automatic |
| ordered1 bytes [stay the same](../convert/tests/convert.rs) and are still read | Automatic |
| [The acceptance test](../examples/branches.rs) of this goal | Automatic with 1,000 nodes, as a step of the check script. By hand with a million |
| [A mapped graph of 100 million nodes](ordered2.md#measurements) is read in place | By hand |
| [A graph larger than memory](ordered2.md#measurements), 7.4 GB within 2 GB, is walked and edited, and each of 25 killed writers left the last reported commit. What was compared after a kill are the rows that were edited: a full audit did not fit | By hand, one run of each step in a container. The page names the limit and the program, and no output was kept. The steps without the limit and without kills are automatic at 2,000 nodes, in the check script. The kills were repeated at a million nodes, where a full audit fits and passed |
| [A graph of QLM](ordered2.md#a-trained-qlm-graph) keeps its behaviour through edits, a merge and compaction | By hand, with 56 operations |

| Missing | Who |
|---|---|
| Power loss on real devices. Only [a simulation](ordered2.md#a-simulated-loss-of-power) was tried | Engine |
| The chunk size, measured on real graphs of QLM. The one that exists is too small to decide it | Engine and QLM |
| A target for scattered walks, agreed with consumers. On git's own history they are 1.8 times slower than ordered1 | Engine and QLM |

## Goal 4: Incremental runtime

**Condition.** The [acceptance test](../roadmap.md#goal-4-acceptance-test) passes under independent review, for more than one consumer on the same engine.

| Evidence | How |
|---|---|
| The four cases that the test must include, each [by itself](../tests/compute_changes.rs) | Automatic |
| Random histories of [changes](../tests/compute.rs), [waiting](../tests/defer.rs) and [learning](../tests/evolution.rs) equal a cold run and a plain recursion | Automatic |
| A panic in any call that a change makes to the consumer leaves [a session](../tests/panics.rs) and [an evolution](../tests/evolution_panics.rs) as they were. Tried for the evolution with one worker, computing at once and without a budget. `settle` and `demand` may keep results they had finished, and a value that panics when it is dropped is not covered | Automatic |
| The [qualification suite](../qualify/tests/schedule.rs) on a building schedule, with mistakes of a consumer that it must notice | Automatic |
| [The whole sequence on a trained QLM model](compute.md#evidence), compared with QLM's own run after each step | By hand |
| [TinyStories](compute.md#on-a-real-model) at three sizes, bit for bit against a plain run | By hand |
| [TinyStories at two sizes learns while it reads](performance.md#a-trained-model-that-learns-while-it-reads) and goes through the four cases in memory, bit for bit against plain loops with LARQL. The model stays frozen. Learned are 17 scales on what its parts add, and one weight on a cache of what followed last time | By hand. The same steps on random weights are a test that CI does not run |

| Missing | Who |
|---|---|
| A review of the acceptance test itself by somebody who did not write it | Independent review |
| QLM's own review, and QLM running on `compute`. Its main branch does not use it. Of two candidates, building the frame again for every token was measured by QLM and dropped: it is 0.7% of the time. Correcting an earlier turn of a session is the one that is left | QLM |
| A second consumer that goes through the whole sequence. The learner on TinyStories lacks the four cases after a restart, compared with a cold run from storage, and the trace. An [independent review](https://github.com/chrishayuk/knotrail/pull/96) found no wrong result, and that this learner [notices few mistakes of the engine](performance.md#a-trained-model-that-learns-while-it-reads) | Engine |
| Learning on a trained QLM model | QLM |

## Goal 5: Computational substitution

**Condition.** A replaced region is accepted only with evidence that covers later edits and observations.

| Evidence | How |
|---|---|
| [Too little evidence publishes nothing](../tests/verdict.rs), one more tick makes it enough, and a later observation refutes it | Automatic |
| [A replacement that agreed and differs later](../tests/substitution.rs) is found and taken back without losing newer work | Automatic |
| A commit and its receipt are [published together or not at all](../tests/substitution.rs) | Automatic |
| **Later edits.** `requalify_at` compares a later commit with the same commit without the replacement. [A later edit can expose a wrong one](../tests/standing.rs), and random series of edits are judged as the two graphs say | Automatic |
| **Close enough.** Under [a tolerance](../tests/tolerance.rs) the verdict is `Within` and never `Accepted` | Automatic |
| **Taken up later.** The independent review found on v0.8.0 that a replacement which a panel accepted from the start [can give wrong values](../tests/late_start.rs) when a session takes it up at a later tick. [A trial from that tick](../tests/trial_from_tick.rs) finds them. The review tried 252 cases of it, by hand, and nothing wrong was accepted within the ticks that were judged | Automatic |
| [On a trained QLM model](substitution.md#evidence), 36 operations became 18, and of 308 removals that passed a short panel a longer one refuted 87 | By hand |

| Missing | Who |
|---|---|
| An independent review of `requalify_at` and of tolerances | Independent review |
| Evidence that covers a new input. It [needs a new observation](substitution.md#a-new-input-needs-a-new-observation) | Engine |
| Something that stops a session from taking a replacement up at a tick that no receipt covers. An evolution does not look at receipts | Engine |
| A program that is not made of the model's own weights and holds in place of a neural part. [On TinyStories](substitution.md#evidence), tried by hand, none has | Engine |

## Goal 6: Scale and native persistence

**Condition.** A consumer opens a model, learns, saves only what is new and goes on after a restart, without storage of its own. Costs are reported at 1, 10 and 100 million nodes.

| Evidence | How |
|---|---|
| [A later save writes only what is new](../tests/archive.rs), and [a killed process loses no saved tick](../tests/archive.rs) | Automatic |
| [A learner](../qualify/tests/learner.rs) that is killed while it saves, goes on, branches from its past and equals a reference without the engine | Automatic, with 500 and 5,000 occurrences. The processes are killed at chosen points of a save |
| [After a restart](../tests/resuming.rs) a save writes only what is new, and [a tick](../tests/unasked.rs) costs nothing for what was never asked for | Automatic |
| [Costs of that learner](performance.md#a-learner-that-is-stopped-and-goes-on) with up to 100 million occurrences | By hand, on the state of 27 December 2026 before the last changes to v0.8 |
| [A learner that opens TinyStories](performance.md#a-trained-model-that-learns-while-it-reads), saves only what is new, is killed inside its saves and goes on. It would not notice every mistake in what is in doubt after a restart | By hand |
| Costs of [storage alone](ordered2.md#measurements) at 1 and 100 million nodes | By hand |
| Costs of [small changes](performance.md#one-small-change-in-a-graph-of-any-size) with up to 4.2 million operations | By hand |

| Missing | Who |
|---|---|
| A place in this repository for the reviewer's test of continuing. It compared sessions of v0.8.0 that were stopped 39,808 times and killed in a save 8,754 times with ones that never stopped, over 2,460 random histories, and found no difference. Right after opening, before `settle`, 16% of the values read as nothing | Independent review |
| The learner measured again on the released v0.8, on a machine that does nothing else | Engine |
| Opening in less time than the whole graph takes, 8 to 15 minutes at 100 million | Engine |
| A consumer outside this repository that opens a real model, learns and goes on | QLM |
| A real model whose ticks change little, so that wrong bookkeeping after a restart would show | Engine |

## Goal 7: Wider queries and algorithms

**Condition.** A consumer uses each one that is added.

| Evidence | How |
|---|---|
| [Bounded paths and a small Cypher subset](../tests/query.rs) for ordered1. [Workbench](../workbench/bridge/src/lib.rs) uses them | Automatic |
| The same queries on ordered2 graphs, [compared with ordered1 on random graphs](../tests/query_graph.rs) and with [what v0.8.0 answered](../convert/tests/convert.rs), with a second limit on the [uses that are read](../tests/query_costs.rs), because one visit against the direction of the uses can read many. The [CLI](../cli/src/answer.rs) uses them | Automatic |
| [What reaches what](ordered2.md#what-reaches-what) in an ordered2 graph, the shortest way and an order, [compared with plain searches](../tests/analysis.rs). The [CLI](../cli/tests/live.rs) uses each of the three | Automatic |

| Missing | Who |
|---|---|
| Workbench still asks ordered1 | Engine |
| A consumer outside this repository | QLM, once it needs one |

The roadmap puts [what QLM needs first](../roadmap.md#first-the-qlm-foundation) before this goal.

## Goal 8: Other languages and accelerators

**Condition.** A consumer outside Rust runs the conformance fixture. Accelerated operations state their numerical contract.

| Evidence | How |
|---|---|
| Python reads the grid and the pinned ordered2 history through two C functions, builds that history again with the same digests, and runs the [sequence of goal 4](../bindings/python/tests/test_acceptance.py) on a small example | Automatic, by [a script of its own](../bindings/check.sh) that CI runs |
| [A written contract](bindings.md#a-contract-for-accelerated-operations) for accelerated operations, tried with [two ways to add numbers](../bindings/python/tests/test_methods.py) on the processor | Automatic, by the same script |
| [A changed method runs only its own operations again](../tests/method.rs), and what follows from them | Automatic |

| Missing | Who |
|---|---|
| An operation on a real accelerator | Engine or a consumer |
| Windows | Engine |

## Goal 9: Hardening and compatibility

**Condition.** Exercise upgrades, fault injection and independent readers.

| Evidence | How |
|---|---|
| **Upgrades.** [Sessions saved by v0.4.2 and v0.7.7](../tests/saved_by.rs) continue with all evidence and compute their results again, [a repository of v0.4.2](../tests/repository_format.rs) is refused by name and left as it was, and [receipts of v0.6.1](../tests/verdict.rs) keep their meaning | Automatic |
| **Upgrades.** The [bytes of an ordered2 history](../tests/pinned.rs) stay the same | Automatic |
| **Faults.** Killed processes in a [repository](../tests/ordered2_recovery.rs) and an [archive](../tests/archive.rs), [every changed byte of a segment](../tests/ordered2.rs), [panics](../tests/panics.rs) and [stops at every point](../tests/budget.rs) | Automatic |
| **Faults.** [Files that are lost, shared or half written](../tests/repository_faults.rs), and a full disk. Seven defects were found and fixed | Automatic, some of it only on macOS |
| **Faults.** [Files that hold something else](../tests/archive_open.rs) are refused and stay as they were | Automatic |
| **Faults.** A process that is killed or [fails at every system call](../tests/storage_steps.rs) that changes a file, [damaged, lost and locked files](../tests/storage_faults.rs), [random histories](../tests/storage_histories.rs) and [several processes](../tests/storage_processes.rs) | Automatic. The system calls and the full disk only on macOS |
| **Readers.** A [Python reader](../scripts/ordered2_reader.py) of ordered2, one of [whole repositories](ordered2-format.md#repositories) and one of [causes](causes.md) | Automatic, as steps of the check script |
| **Upgrades.** Random histories of sessions and evolutions that v0.7.7 saved [are continued](../qualify/tests/upgrade.rs) | By hand. Both tests are ignored and need files that a checkout of v0.7.7 writes |

| Missing | Who |
|---|---|
| An independent reader of ordered1, and of the tables of archives | Engine or independent review |
| Power loss on real devices. Only [a simulation](ordered2.md#a-simulated-loss-of-power) was tried | Engine |

## Goal 10: Stable specification

**Condition.** Publish compatibility commitments backed by conformance fixtures.

| Evidence | How |
|---|---|
| A [draft specification](specification.md) that names the test behind each promise, or says that there is none | Written and reviewed once. The changes made after the review were not reviewed |
| [Every byte of a cause](causes.md), with a fixture and a reader in Python that uses the page alone | Automatic, as a step of the check script |
| Fixtures for [ordered1](../workbench/Fixtures/grid.ktr), [ordered2](../tests/data/ordered2-history.seg), a [saved session](../tests/data/saved-0.7.7.db), [causes](../tests/data/causes.json) and one [output of the CLI](../cli/tests/data/live-status.json) | Automatic |

| Missing | Who |
|---|---|
| A decision on the [compatibility](specification.md#10-compatibility-policy) and [migration](specification.md#11-migration-policy) policies. Both are proposals | The owner of the project |
| A version for repositories and the JSON of the CLI. The owner decided on 27 December 2026 that v0.9 gets them. Causes have one | Engine |
| Every row of the [conformance table](specification.md#13-conformance) that says partly or not yet | Engine |
| A second review of the specification | Independent review |
