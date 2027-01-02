# Where the ten goals stand

[Roadmap](../roadmap.md#goals) · [Draft specification](specification.md) · [Conformance](conformance.md)

This page takes the condition of each goal from the roadmap and says what shows it today, what is missing and who works on it. It was written on 27 December 2026 against v0.8.0, which was released on that day. Rows that name v0.9 or a pull request were added later on that day. In the evening every capability was [judged again](#how-the-capabilities-were-judged) by whether a consumer uses it.

**This is a record of 27 and 28 December 2026.** v0.9.0 and v0.10.0 have been released since, and the standings were not judged again for v0.10.0. Where a row calls v0.9 open or not released, that was so then.

- **Automatic** means that CI shows it at every change, on Linux and on macOS: a test that `cargo test` runs, or a step of the [check script](../scripts/check.sh). Where it is a step of the script and no test, the row says so. A test that is ignored, or that needs files of its own, is not automatic, and the row says who runs it.
- **By hand** means that somebody ran it and wrote down the result. Unless the linked page gives the command and says how often it ran, it is one run whose output was not kept, and nobody else repeated it. The figures are quoted from the linked pages and were not repeated for this one.
- **Open** means a pull request or branch that is not part of this one. What it says about itself is quoted and was not checked here.

**What counts as shown.** Since the evening of 27 December 2026 a capability counts as demonstrated only when an independent consumer uses it through the documented public API: without private access to the engine, without machinery of its own that does the same, and without a path that exists only for research. Tests in this repository stay necessary, and are not enough.

Tables of evidence say what was tested or measured. They were written before this rule and stay as they were. Each goal also has a table of standings, which says what the rule makes of it:

| Standing | Meaning |
|---|---|
| Demonstrated | An independent consumer uses it in its normal work, through the public API. The row says where |
| Experiment only | Something outside this project uses it, but only in an experiment, or in a program made to test or show the engine |
| Tests only | Only tests, measurements or programs of this project show it, also those that it ran by hand with the code of a consumer |
| Not shown | Nothing shows it, or only a simulation, a draft or an open pull request |

**In short: ordered traversal and ten structures in memory are demonstrated, all by one consumer, QLM.** Nothing that stores a graph, runs operations, learns, saves a session or replaces a computation is.

Work falls to three sides: the **engine**, which is this repository, an **independent review**, and **QLM**, the first consumer.

| Goal | Condition met? | What decides it next |
|---|---|---|
| [1](#goal-1-embedded-foundation) | Released, yes. Demonstrated only in part: traversal and structures, not snapshots and the journal | Nothing for ordered1, which leaves the engine. A consumer for `identity` |
| [2](#goal-2-faster-hashing-workbench-and-the-first-experiments) | Published, yes. Nothing in it is demonstrated | A consumer that keeps its graph in ordered2 |
| [3](#goal-3-storage-qualification-and-graph-evolution) | No | A consumer that stores its graph here in its normal work, power loss on real devices, and the chunk size on real graphs of QLM |
| [4](#goal-4-incremental-runtime) | No | A first consumer that runs on it in its normal work, then a second, and an independent review |
| [5](#goal-5-computational-substitution) | No | A consumer that replaces a part of its own computation, an independent review, and a new input that needs no new observation |
| [6](#goal-6-scale-and-native-persistence) | No | A consumer outside this repository, and an opening that does not go through the whole graph |
| [7](#goal-7-wider-queries-and-algorithms) | No. Only tools of this repository use them | A consumer outside it |
| [8](#goal-8-other-languages-and-accelerators) | No. The Python that runs the fixture is part of this repository | A program outside it in another language, and a real accelerator |
| [9](#goal-9-hardening-and-compatibility) | No | The rest of the storage faults, and files of more releases |
| [10](#goal-10-stable-specification) | No | A decision on compatibility |

## How the capabilities were judged

In the evening of 27 December 2026, by a reviewer who had written neither the engine nor this register, and corrected on the same evening after somebody else had checked it. The code of each consumer was read, not its description: which calls it makes, at which version, and whether the path belongs to its normal work.

**Independent** means here: a program with a purpose of its own, which would exist without Knotrail, in a repository of its own, and free to use something else. It does not mean other people. **Every consumer that was found belongs to the owner of Knotrail,** and some were written by agents that work for him. On crates.io no other crate depended on `knotrail` than its own command line. So nothing on this page shows that a stranger can use the engine from its documentation alone.

| Who uses it | Version | Independent? |
|---|---|---|
| [QLM](https://github.com/chrishayuk/qlm), main at `eb595288` | The commit of v0.8.0, with no features | **Yes.** A language model that works on a graph of its own. It uses only the public API, in the code that holds and reads that graph, and deleted its own versions of what it took over. Several modules were made for its needs, so it shows that they serve QLM, not that they are general |
| Unpublished research beside QLM | v0.7.7 | No. An experiment |
| The second program of [the plan](consumer-qualification.md) | v0.8.0 | **Not yet.** It uses only the public API, but what it uses was an experiment when it was judged |
| The third program of the plan | v0.8.0, and in one part a commit of v0.9 that is not released | **Not yet.** Experiments, and tests of the engine. One of these changes tables of Knotrail's files directly, to damage them on purpose |
| Two unpublished experiments | v0.7.3 | No |
| Older unpublished experiments | Several versions before v0.8.0 | No |
| [The website](https://github.com/chrishayuk/knotrail-site), its examples in the browser | v0.8.0 from crates.io | No. It is outside this repository, but made to show the engine |
| The command line, Workbench, the Python binding, `qualify`, the examples and the importers | This repository | No |

[LARQL](https://github.com/chrishayuk/larql) does not use Knotrail: on its published main, at `927d6969`, no file names it. Programs here use LARQL.

- **Run:** the tests of QLM's graph crate, in a copy of the commit above. All 166 passed. QLM's own CI had passed at that commit too. The tests of the second program that use Knotrail passed too.
- **Only read:** everything else. No figure on this page was measured again.

## What stands before v0.9

This is the one list of what v0.9 needed, as it stood on 28 December 2026 when v0.9.0 was prepared. **A box is ticked only where a commit or a test shows it.** What the final qualification has to show is marked as such, and this page does not claim it.

**The list is closed.** The owner fixed the scope of v0.9 on 27 December 2026. Only a wrong answer, lost work or a silent failure can add to it. A gain in speed is a change of its own and waits if it would hold up a correction.

A release also needs the word of the owner.

**Where the figures come from.** Those with a link can be followed there. The others were found by reviewers who did not write the change, in reports that are not published. Each was measured once unless the row says more, and a reader cannot check them yet.

**Beside the list.** A cheaper way to compute causes in [#136](https://github.com/chrishayuk/knotrail/pull/136) is part of v0.9. The Python interface in [#134](https://github.com/chrishayuk/knotrail/pull/134) and its packages in [#135](https://github.com/chrishayuk/knotrail/pull/135) are not part of v0.9. [#128](https://github.com/chrishayuk/knotrail/pull/128) is for a possible v0.8.1 and never goes into main.

### No wrong answer and no lost work

| | Needed | State on 28 December 2026 |
|---|---|---|
| ☑ | **Missing, damaged or inconsistent derived data never silently changes an answer.** It may cost time, or lead to a refusal by name. The same history has to give the same values, graphs, causes and later predictions with results without a limit, exactly enough room, too little, room for one, none, results left out at random, and a restart after every tick. With delayed uses, learning, corrections, substitution and checkpoints | Repaired in [#118](https://github.com/chrishayuk/knotrail/pull/118). After opening a session with one lost result, the next tick could give wrong values, and they were saved. A limit that is too small was enough. Random histories in [`sessions_missing.rs`](../tests/sessions_missing.rs) fail without the repair, and [damaged](../tests/sessions_rows.rs), [exchanged](../tests/sessions_order.rs) and [forgotten](../tests/sessions_forgotten.rs) rows have tests of their own. So do [checkpoints](../tests/sessions_checkpoints.rs). Substitution is in [these histories](../tests/missing/replaced.rs) too: 88 runs with 9,504 calls, half in sessions with `Session::revise_from` and half in evolutions, which start again with `Evolution::rebase`. Limits went from none to room for one result, results were lost at random, and most runs restarted after every call. Four kinds of replacement were taken up, and a fifth, wrong on purpose, was always refused. No answer differed from a computation that never stopped. That is evidence and not a proof. Taking up a replacement inside a session that learns is work for v0.10 |
| ☐ | **The same holds for what says whether a result can be trusted.** Each such mark can be checked by itself, can be made again from the evidence, or is taken as doubt when neither is possible. Tests damage each, alone and together with missing results, and every planted fault that changes a meaning is noticed | The rows that say where a result holds now have digests, a count and a sum, and if these do not fit, [none of them is used](session-format.md#what-says-that-something-can-be-used). Tests damage them. The independent review of #118 merged with #127 and #147 planted 26 faults, and all 26 were noticed. The reviews of [#146](https://github.com/chrishayuk/knotrail/pull/146) and of the whole also planted three faults that no test noticed at first. Each of those has a test now. **Not shown:** that this holds for every fault that changes a meaning. These were chosen by the reviewers |
| ☑ | Whether v0.8.0 has the same fault | No wrong answer in 330 random histories of 25 ticks, with 32,943 reopenings and results lost in nine ways. The same test notices the fault when it is planted. That is evidence and not a proof, and longer histories are being run |
| ☑ | Graph and session saved together in one repository, and `Archive` removed | [#118](https://github.com/chrishayuk/knotrail/pull/118) and [#146](https://github.com/chrishayuk/knotrail/pull/146). One transaction saves both or neither. An outdated save is refused, and a process can be [killed](../tests/sessions_process.rs) at any call. `Archive` is gone |
| ☑ | **A program that converts repositories of v0.4 to v0.8,** compared with what the old version reads | In [#131](https://github.com/chrishayuk/knotrail/pull/131), approved by a reviewer at `e70a28e`: [`knotrail-convert`](cli.md#files-of-earlier-versions). Every commit that a branch reaches came through equal from each of four old versions, in the review and in random histories, also after a stopped writer and through a link. A repository from a program's normal work came through equal too. What stays only in the old file is in the report. The converter is built from the source and not on crates.io |
| ☑ | Sessions that an older version saved are refused by name, the original file stays as it is, and a tool carries over what is practical | The owner decided for a clean break: no code that runs old sessions stays in the engine, and results may be computed again. No tool carries them over. Repositories and files of sessions are [refused by name](../tests/repository_format.rs) |
| ☑ | Checkpoints that are verified and go on as if nothing had stopped | [#127](https://github.com/chrishayuk/knotrail/pull/127), reviewed at `030ad77` and [tested](../tests/sessions_checkpoints.rs) together with the rest. Removing old evidence is designed and not built |
| ☑ | **A check of the names of branches in a repository,** since the format changes only once | [The seal](ordered2-format.md#the-seal), in format 2. It covers branches, notes and saved sessions, what the repository says about itself, and its packs. Of 3,175 changed bits in a file with all of these, 975 were refused, 2,200 changed no answer, and none gave another one ([tests](../tests/repository_seal.rs)). v0.8.0 has no such check: there one changed bit of 321 changed the name of a branch, and audit accepted it. An older whole file and a log without its end still look right, so keep the commit you trust outside the repository |

### One format, and nothing kept twice

This follows the [rule until version 1.0](../CONTRIBUTING.md#until-version-10-one-way-for-each-thing).

| | Needed | State |
|---|---|---|
| ☑ | The command line and Workbench on ordered2 | [#126](https://github.com/chrishayuk/knotrail/pull/126) and [#133](https://github.com/chrishayuk/knotrail/pull/133), reviewed. Answers were compared with those of v0.8.0 |
| ☑ | ordered1 gone from the engine, and only in the converter | In [#141](https://github.com/chrishayuk/knotrail/pull/141). `snapshot`, `journal`, the queries over them and the two modules that convert them are gone. [`knotrail-convert`](cli.md#files-of-earlier-versions) reads ordered1 with v0.8.0 from crates.io, and the engine of this tree makes each commit again |
| ☑ | `Archive` gone, and one way to save a session | In [#146](https://github.com/chrishayuk/knotrail/pull/146). Files of saved sessions that older versions wrote are refused by name and are not converted |
| | Old layouts of receipts and checks gone from the engine | **Not needed for v0.9.** The owner decided on 28 December 2026 that receipts of v0.7 and v0.8 stay readable, since they are evidence of what was judged. `substitution` reads them |

### Cost

| | Needed | State |
|---|---|---|
| ☐ | [The conditions](format-0.9-conditions.md) measured by the reviewer against v0.8.0, **opening without reading everything** first among them. Done when each is met, or the owner has accepted that it is not | Measured for v0.8.0. For v0.9, at `8b860c3`: resuming with an index asks about no use of the graph, where v0.8.0 asks about 2.95 for each occurrence. A new session's first tick on demand asks about none, where v0.8.0 asks about 5.9 for each. Making the index costs more than half of the old resume. Opening still reads the whole pack. At `61863f6`, what was settled at a save read the same right after opening in all 476,074 reads of 600 continued histories. **C4, the first tick after a restart, is not met at `8b860c3`.** With 100,000 occurrences, a restart after tick 100 and results that came back from the file of sessions it still had, demanding the results of tick 101 asked about 1,216,898 uses, where a session that never stopped asks about 11,766. The author and the reviewer measured the same number. The tick after it costs the same as without a restart. With [#118](https://github.com/chrishayuk/knotrail/pull/118), at `ace29f9`, it asked about 11,766 with a restart as well. **The others were measured at `cd1b471` without a limit on saved results, against v0.8.0:** C2 is met for bytes and operations, and open for instructions. After 2,000 ticks a demand read no byte and ran nothing, and opening with one demand took 44.5 billion instructions, against 69.5 in v0.8.0. C3 is met for operations, and the bytes read grow 1.6 times for ten times the size. C4 is met on demand: 802 occurrences were examined at tick 200 with and without a restart, against 161,202 in v0.8.0, and 802 at 2,000 ticks too. It was not measured for eager sessions. **C5 is not met:** the first save after a restart, with 585 new results, reads 47 MB after 200 ticks and 318 MB after 2,000. **C7 is not met,** and v0.8.0 does not meet it either: 176 MB with 100,000 occurrences and 931 MB with 1 million. **C8 is met with one tick,** at 1.22 times the size, **and not with a history:** 4.3 times after 200 ticks and 5.5 times after 2,000, which is 828 MB against 150. **C10 is not met for the bytes read,** which grow 3.7 times for ten times the size, and is met for uses. For a change at the middle of the history it is met for uses: 119,798 after 200 ticks and 1,197,998 after 2,000, against 449,159 and 4,491,959. **The save of that change does not meet it:** it writes 122 MB after 200 ticks and 4.23 GB after 2,000, against 9.0 and 87.9 MB in v0.8.0, and takes 124 billion instructions against 3.9. With a limit of 3 MB the same save writes 23 MB and takes 3.6 billion. C11 was not measured as it is written. With a limit of 3 MB, which drops old results, all files together took 8.4 MB after 2,000 ticks. Nothing was measured at 10 or 100 million occurrences or at 20,000 ticks. **The owner accepted on 28 December 2026 that C5, C7, C8 and C10 are not met in v0.9.0.** Their measurements are the figures that v0.10 is compared with. What is open in C2, C3 and C11 stays open. **Without a limit on saved results, long sessions [open and save more slowly than in v0.8.0](compute.md#what-long-sessions-cost).** The owner's words of 28 December 2026: "Leave the faster-opening optimisation out of v0.9", and later "Accept the documented saving performance regression for v0.9" |
| ☐ | The first save after a restart does not read the repository again | The cause is known: the page cache of SQLite is too small. One case read 463,385 pages, and 5,318 with 64 MB. Not changed in v0.9. The owner's words of 28 December 2026: "Keep the larger SQLite cache separate" |
| ☐ | What a saved result takes is known and can be limited | The owner decided against one fixed number of bytes for all, as condition C5 had it. Needed instead: the measured bytes for each result, with values, identities and provenance apart, a limit that the consumer sets, results dropped safely when it is reached, and growth that stays bounded on representative work. There is a limit, and [a page on how large it should be](performance.md#how-large-the-limit-on-saved-results-should-be) with measurements. **Now measured apart:** a result with a value of 8 bytes takes 136 bytes, which are the value, 32 each for the cause, the identity and the digest, and 32 for numbers. A row that says where it holds takes 72, and 32 more if its provenance differs from the cause. On disk with the indexes, a result with one row takes 306 bytes, against 178 in v0.8.0. After 2,000 ticks there were 4.75 rows for each result, and it took about 980 bytes against 177. **Still open:** bounded growth. With a limit of 3 MB all files took 8.4 MB after 2,000 ticks, but C11, which is the measure for it, was not run as it is written |

### The release itself

| | Needed | State |
|---|---|---|
| ☐ | All checks on macOS at the commit that is released | Part of the final qualification. The pull request of the release says what ran, at which commit and with which result |
| ☐ | A review of the whole, after the last part is in | Part of the final qualification |
| ☐ | Consumers do on the candidate what they do on v0.8.0, with equal results: QLM, the other two programs in [the plan](consumer-qualification.md), and the Python examples | Part of the final qualification. The rest of that plan has to be reached before v0.10 and does not hold up v0.9 |
| | The full [simulated loss of power](releasing.md#the-simulated-loss-of-power) | **Not needed for v0.9,** by the owner's decision of 28 December 2026. It is a condition of 1.0. It last ran at `07f92fc`, where the two tests of saved sessions passed over 41,686 states |
| ☑ | One version number everywhere | 0.9.0 in the library, the command line and the C interface, which asks for exactly that version |

Substitution inside a learning session, prepared execution and faster aggregation are not on this list. They were planned for v0.10. What v0.10.0 left open is in [the roadmap](../roadmap.md#open-after-v0100).

## Goal 1: Embedded foundation

**Condition.** Released as a source preview.

**Evidence.** [v0.1.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.1.0) was released on 25 December 2026 as the first public engineering preview.

**Missing.** Nothing for the release. What it is for, an engine inside another program, is demonstrated only for the parts that store nothing. Each place is in QLM, in `crates/qlm-wgraph/src` unless it says otherwise.

| Capability | Standing | Where, or why not |
|---|---|---|
| Ordered traversal, `visit` | Demonstrated | `policies.rs` |
| `linked` | Demonstrated | `state.rs`, for all its edges |
| `attributes` | Demonstrated | `state.rs` |
| `undo` | Demonstrated | `state/journal.rs` |
| `postings` | Demonstrated | `graph.rs` and `state.rs` |
| `names` | Demonstrated | `node.rs` |
| `rows` | Demonstrated | `dense.rs` |
| `chain` | Demonstrated | `sequence.rs` |
| `compact` | Demonstrated | `region.rs` |
| `walk` | Demonstrated | `path.rs`, and several places in `crates/qlm-block` |
| `acyclic` | Demonstrated | `crates/qlm-block/src/cycle/writes/acyclic.rs` |
| `identity` | Tests only | No consumer was found |
| ordered1 snapshots and the journal | Experiment only | Older unpublished experiments. They leave the engine with v0.9 |

## Goal 2: Faster hashing, Workbench and the first experiments

**Condition.** Both crates are on crates.io.

**Evidence.** [knotrail](https://crates.io/crates/knotrail) and [knotrail-cli](https://crates.io/crates/knotrail-cli) are there, both as 0.8.0 since 27 December 2026.

**Missing.** Nothing for the condition. By the rule, a consumer for any of these:

| Capability | Standing | Why |
|---|---|---|
| Faster hashing | Tests only | Measured here. QLM builds without the features that hash |
| Workbench | Tests only | A program of this repository |
| The command line | Tests only | The same |
| ordered2 and computation as first experiments | Experiment only | See goals [3](#goal-3-storage-qualification-and-graph-evolution) and [4](#goal-4-incremental-runtime) |

## Goal 3: Storage qualification and graph evolution

**Condition.** ordered2 passes its [qualification list](ordered2.md#before-this-can-replace-ordered1). ordered1 is gone, and a converter of its own reads its files.

| Evidence | How |
|---|---|
| Six of the nine points on the list are ticked | See the list |
| An independent reader gives the same verdict on forged histories | Automatic, in the [check script](../scripts/check-ordered2.py) |
| [A killed writer](../tests/ordered2_recovery.rs) leaves a complete history | Automatic with `System`. [By hand](ordered2.md#measurements) with `Device` |
| [Seven defects](../tests/repository_faults.rs) in how a repository handled failed, lost and shared files are fixed. A [backup](../tests/repository_faults.rs) is complete or not there wherever the process stops | Automatic. Stopping at every step only on macOS with arm64 |
| [A simulated loss of power](../tests/power_loss.rs) after every call leaves the old or the new state. With `Durability::System` and a device that has a cache, the newest publications can be gone. It says nothing about real devices | By hand, after a change to what is written or synced. All of it is a [condition of 1.0](releasing.md#the-simulated-loss-of-power) and was left out of v0.9 |
| [Every revision of an ordered1 journal](../convert/tests/convert.rs) becomes a commit, and comes back byte for byte before it is published | Automatic, as a step of the check script |
| Queries on ordered1 files that v0.8.0 wrote [answer as they did](../convert/tests/convert.rs) once the files are converted | Automatic, as a step of the check script |
| [The acceptance test](../examples/branches.rs) of this goal | Automatic with 1,000 nodes, as a step of the check script. By hand with a million |
| [A mapped graph of 100 million nodes](ordered2.md#measurements) is read in place | By hand |
| [A graph larger than memory](ordered2.md#measurements), 7.4 GB within 2 GB, is walked and edited, and each of 25 killed writers left the last reported commit. What was compared after a kill are the rows that were edited: a full audit did not fit | By hand, one run of each step in a container. The page names the limit and the program, and no output was kept. The steps without the limit and without kills are automatic at 2,000 nodes, in the check script. The kills were repeated at a million nodes, where a full audit fits and passed |
| [A graph of QLM](ordered2.md#a-trained-qlm-graph) keeps its behaviour through edits, a merge and compaction | By hand, with 56 operations |

| Missing | Who |
|---|---|
| Power loss on real devices. Only [a simulation](ordered2.md#a-simulated-loss-of-power) was tried | Engine |
| The chunk size, measured on real graphs of QLM. The one that exists is too small to decide it | Engine and QLM |
| A target for scattered walks, agreed with consumers. On git's own history they were 1.8 times slower than ordered1, measured with v0.5.1 | Engine and QLM |
| A consumer that keeps its graph in a repository in its normal work. QLM's main uses no `ordered2` | QLM or another consumer |

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| Commits, and a graph read back from a repository with its history and notes | Experiment only | The second and third program |
| Branches, also from an earlier commit | Experiment only | The second and third program |
| Comparing two commits | Experiment only | The third program |
| Taking a commit back | Experiment only | The second and third program, and the two unpublished experiments |
| A killed writer loses nothing that was reported | Experiment only | The third program |
| Merging | Tests only | |
| Backup | Experiment only | The second program |
| Publishing as a pack | Experiment only | An older unpublished experiment |
| Verifying a whole history | Experiment only | Two unpublished experiments |
| Compaction, mapped graphs and audit | Tests only | |
| Carrying ordered1 over | Tests only | |
| Graphs of 100 million nodes, or larger than memory | Tests only | By hand, here |
| Loss of power on a real device | Not shown | Only simulated |

The team of the second program reports that it has begun to keep its lasting state in a repository of v0.8.0 in its normal work. No cost has been measured and nobody else has checked it, so the first rows stay as they are.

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

The runs on QLM and TinyStories in the table of evidence were made with programs of this project. They show no consumer's normal work.

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| Running only what a change reaches | Experiment only | The second and third program, research beside QLM and unpublished experiments. QLM's main opens no session |
| Computing on demand | Experiment only | The second and third program, and an unpublished experiment |
| Trying a change with a probe | Experiment only | The second and third program, and research beside QLM |
| Stopping where values stay the same | Experiment only | The second program |
| Cause and provenance of a result | Experiment only | The second program |
| Learning, where operations edit the graph | Experiment only | The third program, only in suites that test the engine |
| Withdrawing evidence, budgets and stops, topics, `check` | Experiment only | The same suites |
| Operations that wait | Experiment only | Unpublished experiments. QLM has waiting requests of its own. They were [compared by hand](compute.md#evidence), not replaced |
| Several workers | Tests only | |
| The acceptance sequence, run by a consumer | Not shown | Only programs of this project went through it |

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

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| Trying a replacement and publishing it with its receipt | Experiment only | The third program |
| Asking again with later observations, and in a later commit | Experiment only | The same, in a suite that tests the engine |
| Accepting within a tolerance | Experiment only | The same suite |
| Taking a replacement back | Experiment only | The same suite |
| A session that takes a replacement up with its receipt | Not shown | In an [open pull request](https://github.com/chrishayuk/knotrail/pull/132) |
| Evidence that covers a new input | Not shown | |

## Goal 6: Scale and native persistence

**Condition.** A consumer opens a model, learns, saves only what is new and goes on after a restart, without storage of its own. Costs are reported at 1, 10 and 100 million nodes.

| Evidence | How |
|---|---|
| [A later save writes only what is new](../tests/sessions.rs), and [a killed process loses no saved tick](../tests/sessions_process.rs) | Automatic |
| [A learner](../qualify/tests/learner.rs) that is killed while it saves, goes on, branches from its past and equals a reference without the engine | Automatic, with 500 and 5,000 occurrences. The processes are killed at chosen points of a save |
| [After a restart](../tests/sessions.rs) a save writes only what is new, and [a tick](../tests/unasked.rs) costs nothing for what was never asked for | Automatic |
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

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| Saving a session and going on in a new process | Experiment only | The third program and an unpublished experiment, with the way to save that v0.8 had and v0.9 replaces |
| A program that is killed and goes on, without storage of its own | Experiment only | The third program |
| The [log of a session](session-format.md) | Tests only | In no release |
| Costs at 1, 10 and 100 million | Tests only | By hand, here |
| A consumer that opens a real model, learns and goes on | Not shown | |

## Goal 7: Wider queries and algorithms

**Condition.** A consumer uses each one that is added.

| Evidence | How |
|---|---|
| [Bounded paths and a small Cypher subset](../src/cypher.rs) on ordered2 graphs, [compared with a plain search on random graphs](../tests/query_graph.rs) and with [what v0.8.0 answered](../convert/tests/convert.rs), with a second limit on the [uses that are read](../tests/query_costs.rs), because one visit against the direction of the uses can read many. The CLI and Workbench use them through [one function](../cli/src/answer.rs) | Automatic |
| [What reaches what](ordered2.md#what-reaches-what) in an ordered2 graph, the shortest way and an order, [compared with plain searches](../tests/analysis.rs). The [CLI](../cli/tests/live.rs) uses each of the three | Automatic |

| Missing | Who |
|---|---|
| A consumer outside this repository | QLM, once it needs one |

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| Bounded patterns and Cypher | Tests only | The command line and Workbench |
| What reaches what, the shortest way, an order | Tests only | The command line. QLM searches its own graph with `walk` |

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
| A program outside this repository that uses the binding or the C functions | A consumer |

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| The C functions and the Python package | Tests only | The Python that uses them was written here |
| The contract for accelerated operations, and a changed method | Tests only | No consumer declares a method |
| An operation on a real accelerator | Not shown | |
| Windows | Not shown | |

## Goal 9: Hardening and compatibility

**Condition.** Exercise upgrades, fault injection and independent readers.

| Evidence | How |
|---|---|
| **Upgrades.** [A repository of v0.4.2 and sessions saved by v0.4.2 and v0.7.7](../tests/repository_format.rs) are refused by name and left as they were, and [receipts of v0.6.1](../tests/verdict.rs) keep their meaning | Automatic |
| **Upgrades.** The [bytes of an ordered2 history](../tests/pinned.rs) stay the same | Automatic |
| **Faults.** Killed processes in a [repository](../tests/ordered2_recovery.rs) and at [saving sessions](../tests/sessions_process.rs), [every changed byte of a segment](../tests/ordered2.rs), [panics](../tests/panics.rs) and [stops at every point](../tests/budget.rs) | Automatic |
| **Faults.** [Files that are lost, shared or half written](../tests/repository_faults.rs), and a full disk. Seven defects were found and fixed | Automatic, some of it only on macOS |
| **Faults.** [Files that hold something else](../tests/ordered2_open.rs) are refused and stay as they were | Automatic |
| **Faults.** A process that is killed or [fails at every system call](../tests/storage_steps.rs) that changes a file, [damaged, lost and locked files](../tests/storage_faults.rs), [random histories](../tests/storage_histories.rs) and [several processes](../tests/storage_processes.rs) | Automatic. The system calls and the full disk only on macOS |
| **Readers.** A [Python reader](../scripts/ordered2_reader.py) of ordered2, one of [whole repositories](ordered2-format.md#repositories) and one of [causes](causes.md) | Automatic, as steps of the check script |

| Missing | Who |
|---|---|
| An independent reader of the rows that say where saved results hold. The [reader of sessions](../scripts/read-log.py) reads the log and not these | Engine or independent review |
| Power loss on real devices. Only [a simulation](ordered2.md#a-simulated-loss-of-power) was tried | Engine |

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| Saved work of older versions | Tests only | No consumer was found that carried any over |
| Behaviour under faults and damage | Tests only | One suite of the third program damages files too, but it exists to test the engine |
| Second readers of the formats | Tests only | Separate code that works from the written format, but made in this project |

## Goal 10: Stable specification

**Condition.** Publish compatibility commitments backed by conformance fixtures.

| Evidence | How |
|---|---|
| A [draft specification](specification.md) that names the test behind each promise, or says that there is none | Written and reviewed once. The changes made after the review were not reviewed |
| [Every byte of a cause](causes.md), with a fixture and a reader in Python that uses the page alone | Automatic, as a step of the check script |
| Fixtures for [ordered1](../workbench/Fixtures/grid.ktr), [ordered2](../tests/data/ordered2-history.seg), a [saved session](../tests/data/session-4.db), [causes](../tests/data/causes.json) and one [output of the CLI](../cli/tests/data/live-status.json) | Automatic |

| Missing | Who |
|---|---|
| A decision on the [compatibility](specification.md#10-compatibility-policy) and [migration](specification.md#11-migration-policy) policies. Both are proposals | The owner of the project |
| A version for repositories and the JSON of the CLI. The owner decided on 27 December 2026 that v0.9 gets them. Causes have one | Engine |
| Every row of the [conformance table](specification.md#13-conformance) that says partly or not yet | Engine |
| A second review of the specification | Independent review |

| Capability | Standing | Who uses it, or why not |
|---|---|---|
| Fixtures for the formats | Tests only | Nobody outside was found who reads them |
| Commitments on compatibility | Not shown | Both policies are proposals |
