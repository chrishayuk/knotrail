# Knotrail roadmap

**A persistent, versioned computational graph engine.** It is embedded, works offline and knows nothing about any particular model. These are engineering priorities without promised dates.

## Who owns what

Knotrail runs the graph. Consumers say what it means.

| Knotrail | Consumers |
|---|---|
| Graph representation | Domain semantics |
| Persistent storage | Model architecture |
| Execution scheduling | Operation implementations |
| Dependency tracking | Mathematical operators |
| Cache management | Cache validity requirements |
| Invalidation propagation | Domain-specific dependencies |
| Revision management | Learning and acquisition |
| Execution tracing | Interpretation of results |
| Persistent state, all of it | Nothing that outlives a process |

An operation is supplied by the consumer and called by Knotrail. The library never contains a tensor kernel, a model format or a learning rule. QLM, Glimmer and unrelated applications use the same infrastructure.

**Equal current outputs never imply equivalent future computation.** Every release must hold to this. Knotrail reuses a result only when the consumer's validity requirements are met.

**Whatever changes later computation or learning is represented, versioned and recoverable.** A cache may disappear. Anything whose loss would change what a consumer learns next belongs in the graph, in the evidence or in a result.

**Knotrail is the only store.** Decided on 2 January 2027. A consumer keeps no caches, sidecar files, private packs, databases or structures that outlive a process. Working memory inside one computation is allowed, and its results land in nodes. What a consumer needs and Knotrail lacks, such as an index, faster lookups or partial loading, becomes a Knotrail issue in general terms. A workaround is allowed while it waits, if it is labelled, names that issue and has a date for its removal. A model that is handed on is a pinned export of a commit that Knotrail itself opens, not a format of the consumer's.

## Goals

Ten goals lead to a stable engine. **A goal is not a version.** Releases carry whatever is ready, and a goal is reached only when its condition is met.

| Goal | Focus | Done when |
|---|---|---|
| **1** | Embedded foundation | Released as a source preview |
| **2** | Faster hashing, native Workbench, ordered2 storage with an experimental format, and computation | Both crates are on crates.io |
| **3** | Storage qualification and graph evolution | ordered2 passes its [qualification list](docs/ordered2.md#before-this-can-replace-ordered1). ordered1 is gone, and a converter of its own reads its files |
| **4** | Production-quality incremental runtime | The [acceptance test](#goal-4-acceptance-test) passes under independent review, for more than one consumer on the same engine |
| **5** | [Computational substitution](docs/substitution.md) | A replaced region is accepted only with evidence that covers later edits and observations |
| **6** | Scale and native persistence of computation | A consumer opens a model, learns, saves only what is new and goes on after a restart, without storage of its own. Deleting everything but its Knotrail repository and rebuilding gives identical results. Costs are reported at 1, 10 and 100 million nodes |
| **7** | Wider queries and graph algorithms | A consumer uses each one that is added |
| **8** | Language bindings and hardware acceleration | A consumer outside Rust runs the conformance fixture. Accelerated operations state their numerical contract |
| **9** | Hardening and compatibility | Exercise upgrades, fault injection and independent readers |
| **10** | Stable engine and storage specification | Publish compatibility commitments backed by conformance fixtures |

QLM integration proceeds alongside these goals.

### Where it stands

In short. The [acceptance register](docs/acceptance.md) names the evidence for each goal, what is missing and who has to supply it.

By the rule of 27 December 2026, a capability counts as demonstrated only when an independent consumer uses it through the public API. **Today that holds for ordered traversal and ten structures in memory, which QLM uses.** So goals 1 and 2 are released, but goal 1 is demonstrated only in part and goal 2 not at all. Nothing in the table below is demonstrated yet. What it says has passed was run by programs of this project.

| Goal | Available | Still open |
|---|---|---|
| **3** | Everything listed below, with compaction run on request. The acceptance test passes at a million nodes | Power-loss tests, the chunk size on large graphs of QLM, and a target for scattered walks |
| **4** | Every capability listed below. Evolution and deferral came with v0.3.0. The acceptance sequence passes on a trained QLM model | Independent review, a [settled API](docs/adopting.md), a first consumer that runs on it in its normal work, learning on a trained QLM model, [stopping early where only evidence changes](#three-kinds-of-change), qualified caches and a second consumer that is fully qualified. Resource accounting is a prototype |
| **5** | [Replacing a region of any shape](docs/substitution.md) with a contract, a receipt and a way back. A replacement can be asked again with later observations and [in a later commit](docs/substitution.md#after-later-edits), exactly or within a declared tolerance. Resources that kept commits still need can be listed | Independent review of the later checks, a program in place of a neural part, panels that continue a live session, finding regions by behaviour, and CLI and Workbench views |
| **6** | A [learner](docs/performance.md#a-learner-that-is-stopped-and-goes-on) that keeps everything in Knotrail, is killed and goes on, and equals a reference without the engine | Opening after a restart takes time for every tick and for the whole graph, 8 to 15 minutes at 100 million nodes. A consumer outside this repository |
| **7** | [What reaches what](docs/ordered2.md#what-reaches-what), the shortest way and an order, used by the CLI. [Bounded patterns](docs/query-planning.md) on ordered2 graphs | A consumer outside this repository. Strongly connected components and wider patterns wait for one |
| **8** | A C interface of two functions and a [Python package](docs/bindings.md) that runs the conformance fixture. A contract for accelerated operations | Publishing them, a program outside this repository that uses them, and a real accelerator under that contract |
| **9** | [Faults at every system call](docs/ordered2.md#what-faults-do), files of v0.4.2 and v0.7.7, and Python readers of repositories and causes | Power loss and Windows |
| **10** | A draft [specification](docs/specification.md) that names the test behind each promise | The owner's decision on what is promised, and the promises that have no test yet |

**Each consumer is audited against the rule.** It lists every file, cache and directory it writes, each marked as Knotrail storage, transient, or a breach. A breach becomes a Knotrail issue or a labelled workaround. The audits are the evidence for goal 6, and they decide what the next release contains.

Available means opt-in, with an API that can change before 1.0 and an experimental format on disk. [What you can count on](docs/adopting.md#replace-your-own-graph-structures) has the details.

### Towards v1.0

Released. The [changelog](CHANGELOG.md) has all of it.

| Release | Date | What it brought |
|---|---|---|
| **v0.9.0** | 28 December 2026 | One storage format, and computation that persists in one file with its graphs. Checkpoints that are verified, an audit of every saved session, and recovery. Opening still [reads every saved result](docs/performance.md#opening-without-a-limit-is-slower-than-in-v080) unless a limit is set. See the [proposal](docs/storage-0.9.md) it was built from |
| **v0.10.0** | 29 December 2026 | [Limits on memory](docs/compute.md#limits-on-memory) for long runs, and [doubt that a restart does not forget](docs/compute.md#when-a-result-was-found-to-be-wrong) about what was learned from a wrong result. Trying one change after another takes about half the instructions. Two faults of v0.9.0 repaired that could lose commits or give wrong values |
| **v0.10.1** | 29 December 2026 | A repair. With a limit on the ticks that are held, an evolution could [learn wrong graphs](docs/compute.md#graphs-that-v0100-learned-wrongly-under-a-limit) without a word |
| **v0.10.2** | 30 December 2026 | A repair. After a result was found to be wrong, one evolution in doubt could share its results with others. A save that would have to drop results that can be the only copy [is now refused](docs/compute.md#when-a-save-is-refused-because-of-suspect-results). Checkpoints in long runs are cheaper, also for graphs that learn, and so are saves after a result was found to be wrong |
| **v0.10.3** | 1 January 2027 | [`Graph::visit`](docs/ordered2.md), which reads all or much of a stored graph once, in order, without keeping it |
| **v0.11.0** | 1 January 2027 | An experiment, off unless it is asked for: [stored graphs in fewer bytes](docs/compact-storage.md), with every identity unchanged. For everybody: a first commit in less memory, and edits in long rows that follow what changed |
| **v0.11.1** | 2 January 2027 | [Python](docs/python.md) from PyPI, with `pip install knotrail`, and an import of a new graph use by use in less memory |
| **v0.12.0** | 2 January 2027 | The compact form, still an experiment, writes less: a large commit as what it changes, and places in place of identities. 0.11.0 and 0.11.1 refuse what it writes. `audit` reads without keeping the graph |

Planned contents, without dates.

| Release | Focus |
|---|---|
| **v0.12.x** | Memory within a budget: checking a history, writing a large commit, and checking while opening. Identities computed only when something asks for them. The compact form loses its experimental label once its long random histories and a run of a large consumer graph pass. [The list](https://github.com/chrishayuk/knotrail/milestone/1) |
| **v0.13** | What the audits show consumers need in order to keep nothing outside Knotrail: incremental recompute fast enough that no consumer runs a loop of its own, exports without history or indexes, and large objects that never change, kept by pin. Each needs several consumers, as the rule says |
| **Later** | A derived index over large text, if consumers show it is needed. In the compact form, indexes that are built when a read needs them, with progress and a way to stop (today one is built again on request, and goes on after an interruption), and compaction in a fixed amount of memory. [What is open after v0.10.0](#open-after-v0100) |
| **Without a date** | Parked while consumers come first: acceleration, interoperability and qualification |
| **v1.0** | Stability, compatibility, and guarantees that somebody independent has verified |

**From v0.13 on, a new capability comes in only when several consumers have shown that it is necessary.** Making what exists faster is not a new capability, so it does not have to wait for that. Where this page says that something waits for a consumer, it means several from v0.13 on.

Decided on 27 December 2026:

- **ordered1 goes before v1.0.** The CLI, the Workbench and Cypher queries first move to ordered2 and must answer as before. A converter that stands alone keeps old files readable. The engine no longer has ordered1.
- **v0.9 may break the saved format once.** The specification is written and reviewed before any code. It did, and v0.10.0 opens files of v0.9.0.
- **Power loss is simulated first.** Real power cuts need hardware that may break. Decided on 28 December 2026: the [full simulation](docs/releasing.md#the-simulated-loss-of-power) is a condition of v1.0 and was left out of v0.9.

Each release before v1.0 also has to leave less behind than it found, by the [rule of one way for each thing](CONTRIBUTING.md#until-version-10-one-way-for-each-thing): v0.9 for how things are stored, v0.10 for how a computation is changed and revised, v0.11 for how it is made faster. Consumers move with it and delete what was replaced.

What v0.9 needed, as it stood when v0.9.0 was prepared, is in [one list](docs/acceptance.md#what-stands-before-v09).

#### Open after v0.10.0

Three programs are to [do their own work on the engine](docs/consumer-qualification.md). That was planned for before v0.10, and no page here shows yet that it was reached. After it come these, in this order. The first three are about cost and come before anything new about replacing computations. Each needs a consumer that uses it through the public API. By the [rule for v0.12 and later](#towards-v10), a row with only one consumer waits for a second one, except where it is only about speed or the second column gives another reason:

| Wanted | Who needs it | What is known |
|---|---|---|
| Executions that are prepared once and repeated | A program that tries many changes and keeps few. Speed does not wait. A mode of its own waits for a second consumer | A study found that most of the cost of such a trial can go with every guarantee kept. No second consumer gained enough from a mode of its own. **In part in v0.10.0:** a trial after another one [takes about half the instructions](docs/performance.md#trying-one-change-after-another), without a new mode |
| The cause of an operation with many inputs built from what changed | QLM. Only speed, so it does not wait | Today it is built over all inputs. In a synthetic test with 360 inputs and one that changed, following the change took about 0.8 ms |
| Changes in memory that are published at chosen points, and not one commit for each step | QLM, for training. Planned for a later release of v0.10, before the rule begins, so it does not wait | About 45 of 50 KB for each step were the steps between, in a synthetic test. A session can move to a copy of the present graph without parents today, at a price that follows the size of the graph. A study recommends one call that lets go of every commit in memory that the named ones do not need. As a trial of 36 lines, not reviewed, it kept 100,000 steps in 296 MB and not 7,171 MB, for 8% more instructions, with equal results. It changes no format |
| One replacement after another inside a session that learns | Two: QLM, and a program that changes its own graph | A session can take up one replacement in [a pull request](https://github.com/chrishayuk/knotrail/pull/132) that is not merged, and a session that learns none |
| A consumer that learns, saves, stops, goes on and uses what it learned, through the public API alone | A program that changes its own graph. This is a proof with what exists, not a new capability | The storage that it needs came with v0.9.0 |
| A new branch and its first commit in one write | The command line, for `repoint` on a new branch. Planned for a later release of v0.10. It closes a weakness and is no new capability, so it does not wait | Today [these are two writes](docs/cli.md#commands). If the second one fails, the new branch is left at the earlier commit |

### Goal 3 — Graph evolution

Typed node and edge properties, stable edge identities, incremental transactions, branching and merging, structural diffs, reads of any past revision, background compaction, historical provenance, and backup and recovery.

**Acceptance test.** Create a million-node graph and branch it. Change each branch independently, compare them and merge the compatible changes. Reproduce every historical state exactly. Overlapping changes must be refused, and compaction must change no identity.

### Goal 4 — Incremental runtime

| Capability | Purpose |
|---|---|
| Executable operations | Run computation supplied by the consumer |
| Dependency tracking | Know what depends on what |
| Invalidation | Identify affected results |
| Incremental execution | Recompute only affected operations |
| Memoisation | Reuse valid results |
| Lazy evaluation | Compute on demand |
| Scheduling | Run independent work concurrently |
| Deterministic replay | Reproduce previous calculations |
| Execution tracing | Explain how results were produced |
| Intervention | Modify intermediate computation |
| Evolution | Let operations edit the graph that later ticks run on |
| Deferral | Keep an operation pending until what it needs arrives, then complete it and everything that waited for it |

The [acceptance test](#goal-4-acceptance-test) uses a real QLM graph. QLM and Glimmer supply the operations.

### Goal 5 — Computational substitution

| Step | Question | State |
|---|---|---|
| Fit | Did a replacement touch only its region? | Prototype, for any number of occurrences on either side |
| Evidence | Does whatever reads the region see the same? | Prototype. The consumer supplies the contract |
| Publication | Are the change and its evidence kept together? | Prototype, in one transaction |
| Requalification | Does the evidence still hold with observations made later? | Prototype |
| Later edits | Does it still hold in the graph as others have changed it since? | Prototype. A check names its receipt and its commit. A replacement that was itself changed is refused, not judged |
| Tolerance | Is it close enough, in the consumer's terms? | Prototype. A receipt names the terms and never looks exact. How far several such replacements add up is not tracked |
| Way back | Can a replacement be taken back without losing later work? | Prototype |
| Release | When may the weights of the old part be deleted? | The references are listed. Deleting is the consumer's |
| Discovery | Which parts could be replaced? | A region can be found between chosen results and inputs. Finding one by its behaviour is open |
| Real use | Can a program take the place of a neural part? | Open. [On trained models](docs/substitution.md#evidence), operations were merged, learned reads removed, and one feed-forward block of TinyStories-1M replaced by itself in 16 bits within a tolerance. A table in its place was found out |

### Deferral

ABSYS, Q-systems, Oz and concurrent constraint languages could suspend a computation, keep rival readings and resume when information arrived. A consumer should not have to build that again. Knotrail keeps what is pending, why, and what it wakes. The consumer decides what missing evidence means, which reading is right and when to commit.

| Step | Subject | State |
|---|---|---|
| DEFER-001 | Pending as a first-class result | Prototype |
| DEFER-002 | Wake-up when a dependency changes | Prototype |
| DEFER-003 | Cascading wake-up without further input | Prototype |
| DEFER-004 | Waiting across a restart | Prototype |
| DEFER-005 | Missing and barring dependencies | Prototype, for an operation's own row and for [topics anywhere in the graph](docs/compute.md#conclusions-that-rest-on-absence). Results of whatever is found there still need [a register](docs/compute.md#loops-and-absent-things) |
| DEFER-006 | Rival alternatives and independent witnesses | Prototype. Equal alternatives do not share runs |
| DEFER-007 | Cycles and quiescence | Prototype for cycles with a delay, which [come to rest](docs/compute.md#loops-and-absent-things). Others are refused |
| DEFER-008 | Correction and retraction | Prototype |
| DEFER-009 | Cancellation and resource accounting | Prototype. One [budget](docs/compute.md#what-a-call-may-spend) covers a whole wake-up, and the caller can stop it |
| DEFER-010 | Independent QLM qualification, then retiring its duplicate | [Requests that wait agree](docs/compute.md#evidence) in 1,000 random sessions. Its rule for replaced observations can run as an operation and agrees in all but 5 of 400 sessions, where QLM had retired an observation for good. QLM's own review is open |

Every step needs an example that has nothing to do with language models. Shared partial information, where several constraints narrow one value, is not planned as a separate mechanism yet. A consumer can represent it as values.

### Three kinds of change

An edit can change the graph, a number and the evidence for that number, each without the others. Glimmer showed it. Exchanging the two operands of one addition changed the graph and how the result came about, but not a single bit of any result. The engine still ran 15 operations again.

| Change | What must follow |
|---|---|
| Structural | A new graph identity and new dependencies |
| Computational | Operations that read a changed number run again |
| Evidential | Provenance and whatever interprets it are brought up to date |

Each use now says whether its reader [depends on the value alone](docs/compute.md#values-and-evidence) or on its history as well. On a [test chain](tests/compute_changes.rs) of the same length, 15 runs become one, and every kept result shows its new provenance. The Glimmer run predates this. The default stays strict, because **equal numbers do not mean equal future computation**.

What is missing most is speed. Every later operation is still looked at, though it does not run. With cheap operations that is nearly all of the time.

| Step | Question | Done when | State |
|---|---|---|---|
| PROP-001 | Can values alone stop a change on real weights? | Glimmer's exchange reruns one operation, and every result equals a cold run | Holds at [every addition of TinyStories](docs/compute.md#on-a-real-model) 1M, 8M and 33M. Open on Glimmer |
| PROP-002 | Can each use say what it depends on: the value, or the history as well? | Two readers of one operation differ, and only the one that needs history runs | Prototype |
| PROP-003 | Can evidence be brought up to date without computing? | A kept result reports its new provenance, equal to that of a cold run, with no operation run | Prototype |
| PROP-004 | Do order, delay and waiting hold up? | Random histories with ordered, delayed and pending uses match a cold run under every mix of declarations | Prototype. Learning, restarts, refusals and stops are included |
| PROP-005 | Does the engine stop looking as early as it stops running? | Work after an unchanged value does not grow with what lies behind it | Prototype. [`Session::skip_provenance`](docs/compute.md#stopping-where-values-stay-the-same) examines 1 operation instead of 1,000,001, or 2 with an audit. Direct readers of what is audited are still looked through |
| PROP-006 | What does a wrong declaration do? | A check compares with strict propagation and names the use that was declared wrongly | Prototype. [`Session::check`](docs/compute.md#values-and-evidence) compares with a cold run. It names the operation and the value-only uses it read, not the single use |

A [budget](docs/compute.md#what-a-call-may-spend) on logical work keeps PROP-005 from holding everywhere. It refuses the same calls whatever is held, but the size of the full walk is not known without walking it. So stopping early is a choice, and a bound on logical work suspends it.

## What QLM needs next

An audit of QLM on 25 December 2026 found 71 graph mechanisms in its own code. 27 belong to QLM. 30 are shared, where the structural part could move. 14 need something generic that Knotrail lacks or has not qualified. A mechanism counts as retired only after QLM deletes its own copy and an independent review agrees.

### First: the QLM foundation

On 27 December 2026 the two of these four that Knotrail can still help with are W01 and W16. QLM is solving W03 itself, in its [pull request 405](https://github.com/chrishayuk/qlm/pull/405), which was open on that day, and keeps its own code for W17, as [the trial below](#a-trial-of-w17-on-qlm) advised. Its inventory records neither decision yet. The day before, QLM's [inventory](https://github.com/chrishayuk/qlm/blob/main/docs/architecture/graph-implementations.md) had 55 left, and only four of them still waited for Knotrail. **These four come before wider queries and algorithms.**

| QLM's name | Need | Knotrail today | Done when |
|---|---|---|---|
| W01 | A graph changed in place, all or nothing and within a budget | [`linked::Linked`](docs/architecture.md#both-directions-together) for uses, with [`undo`](docs/architecture.md#edits-in-place-that-can-be-taken-back) and [`names`](docs/architecture.md#numbers-for-names). [`Attributes`](docs/architecture.md#attributes-and-who-holds-a-value) hold values, and [`Identities`](docs/architecture.md#ids-that-outlive-a-number) notice a reused number. **QLM's main runs on `Linked` and `Attributes`** since 27 December 2026. Open: ids in QLM | QLM's typed writes run on it with equal orders, charges and refusals at every limit |
| W03 | Positions in a sequence that do not depend on when a node was made | [`chain::follow`](docs/architecture.md#one-line-in-the-order-of-its-links) checks a finished line. Nothing keeps one up to date. QLM found that its stored successor is a stale copy after an edit, and wants to fix that itself without a general index | QLM reads the successor from the next token, and drops the copy |
| W16 | Closing a region with every index right afterwards | `Linked::close` and `Attributes::close`, in use in QLM. It still opens and closes regions and charges for them itself | QLM's region tests pass on it, nested regions included |
| W17 | Conclusions that rest on something absent, also after an edit is taken back | `watch::Ruled` replaced QLM's rule in a trial, also through undo, panics, regions and reused numbers. [It gained QLM nothing](#a-trial-of-w17-on-qlm), so QLM keeps its own, and v0.8 removed `watch` | A conclusion holds after any edit, undo or reuse exactly if a cold check says so |

After that come the 25 that both share, where only the structural part can move.

### A trial of W17 on QLM

On 26 December 2026 an isolated copy of QLM's graph crate ran on `watch::Ruled` instead of its own rule for remembered proofs. **The advice was to keep QLM's own.** The meaning is the same, and nothing is gained. Nothing else used `watch`, so v0.8 removed it. [v0.7.7](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#what-a-conclusion-rests-on) is the last version that has it.

- **The same answers.** All 1,902 of QLM's Rust tests pass on both copies. New tests compare every proof with two plain checks of the whole graph, through 400 random histories of edits, refusals, panics, nested regions, reused numbers and forks. Both copies pass them too.
- **38 more lines.** The file grows from 111 to 149 lines without comments and tests. The two rules say what QLM's five conditions said.
- **What QLM still owns** is nearly all of it: the topics, its private markers, the exact edge, the comparison of type names, that all proofs end together, and how they come back after a refusal. `Ruled` only stores the nodes and answers `affects`.
- **Why not `Watches`.** It would list every topic of every node, and has no place for the exact edge. It could end one proof and keep the others. In QLM's tests that would have kept 358 of the 1,885 calls that were lost in 923 ends, so there is little to win.
- **13 planted faults were all caught**, such as a change that is not reported or an undo that does not restore. Three of them only by the new tests: either side of an edge that is renamed in place, and proofs reached in an open region. QLM can use those tests without the rest.

| 1,000 roots, 3 inputs each | QLM's own | `Ruled` | `Watches` |
|---|---:|---:|---:|
| Bytes for each root, peak | 49 | 50 | |
| Bytes for each input, peak | 20 | 20 | |
| Bytes for each node of both kinds, peak | 27 | 27 | 1,690 |
| Remember a root with its inputs | 337 ns | 420 ns | 2,700 ns |
| Ask for a proof | 9 ns | 9 ns | |
| Add a use, nothing remembered | 20 ns | 20 ns | |
| Set an attribute, nothing remembered | 129 ns | 140 ns | |
| Add a use of a watched kind elsewhere | 81 ns | 70 ns | |
| Refuse 64 edits | 3.5 µs | 3.4 µs | |
| Close a region of 512 nodes, half kept | 47 µs | 47 µs | |

These are the best of 31 runs in turn on a busy machine, at a load of 19 to 84 on 16 cores. Medians vary by more than most of the differences. `Watches` was filled with the same topics outside QLM's graph, so only its first cost can be compared. Remembering takes longer, probably because `set` builds a record for undo each time, which QLM does not need. Not shown: time on a trained model.

### Keep distribution possible

Knotrail stays embedded. Running one graph on several machines is not planned before 1.0, but these rules cost little now and much later:

- A number says where a node is and an id which node it is. Anything that is stored or leaves a process names a node by its id, together with the graph and the branch.
- A result says which revision of its inputs it rests on. Results from different revisions are never combined silently.
- What a region needs from outside, and what the outside needs from it, can be listed.
- An operation declares whether it is deterministic. Nothing else could run elsewhere and be compared.

### The needs one by one

| Order | Generic need | Knotrail today |
|---:|---|---|
| 1 | Uses of a target in order of arrival | [`linked::Incoming`](docs/architecture.md#uses-in-order-of-arrival), **in use**. QLM deleted its own index |
| 2 | Outgoing slots by relationship, counting repeats and misses | [`linked::Outgoing`](docs/architecture.md#outgoing-uses-by-relationship). **In use**. QLM deleted its own index |
| 3 | A written contract for each order, and one for reindexing when a region closes | The [contract](docs/architecture.md#five-orders) is written. [`compact::keep`](docs/architecture.md#keep-part-of-the-newest-nodes) finds what a region keeps and its new numbers. A trial QLM build on it passes QLM's graph tests |
| 4 | Invalidation when something absent appears | [Topics](docs/compute.md#conclusions-that-rest-on-absence) in `compute`, for what occurrences declare anywhere in the graph. Until v0.7.7 [`watch::Watches`](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#what-a-conclusion-rests-on) did it for structures an application keeps itself. QLM named a real case: proofs that rest on a node having no later version. In a trial build `Watches` answered every such question next to QLM's own rule through 1,410 tests, millions of times, without a difference. With QLM's six relations it takes about 2,000 bytes for each node, where QLM's set takes about 20. `watch::Ruled` stores the nodes alone, in the same kind of tree as QLM does. A trial build that runs on it instead of QLM's rule passes the same tests. It needs more lines than it replaces, since QLM's rule is one short file, so it is worth it only where several such rules exist. The [second trial](#a-trial-of-w17-on-qlm) has the numbers |
| 5 | One budget for a whole wake-up, checked before each read, and a caller that can cancel | Prototype. A [budget](docs/compute.md#what-a-call-may-spend) covers a whole call and is checked before each row. Not run on QLM's requests |
| 6 | Reversible typed writes that restore every index | [`undo::attempt`](docs/architecture.md#edits-in-place-that-can-be-taken-back). A trial QLM build on it passes QLM's own journal tests, which refuse at every limit |
| 7 | Order and cycle checks over proposed and existing edges together | Cycles: [`acyclic::closes_cycle`](docs/architecture.md#would-a-plan-close-a-cycle). A trial QLM build on it passes QLM's own cycle tests, charges included. Order: [`chain::follow`](docs/architecture.md#one-line-in-the-order-of-its-links), with the same result |
| 8 | Stable typed names through branches, undo and reuse | Edge and occurrence IDs are stable in ordered2. [`names::Names`](docs/architecture.md#numbers-for-names) tells whether a number still means the same name |
| 9 | Indexes by token, type, attribute and dense row | Attribute: [`attributes::Attributes`](docs/architecture.md#attributes-and-who-holds-a-value), **in use**. Dense rows: [`rows::Rows`](docs/architecture.md#one-row-of-values-per-owner), with the same result. [`postings::Postings`](docs/architecture.md) keeps owners by token or type. A trial QLM build on it passes all of QLM's tests and needs less memory |

**Where each stands**, on 26 December 2026. Available means published here. Trial means that all of QLM's tests pass on it in an isolated copy. Reviewed means that QLM's own review accepted it. Adopted means that QLM deleted its own.

| Need | Available | Trial | Reviewed | Adopted |
|---|---|---|---|---|
| Incoming and outgoing uses | Yes | Yes | Yes | Yes |
| Directed order and typed undo | Yes | Yes | Yes | Yes |
| Cycle check | Yes | Yes | Yes | Yes |
| Posting indexes by token and type | Yes | Yes, with less memory | Yes | No, the change waits for QLM's owner |
| Dense rows | Yes | Yes | Yes | Yes |
| Attribute index and names | Yes | Yes | Yes | No, in the same change |
| Region closing | Yes | Yes | Looks sound, not finished | No, a change is open |
| [Walks that start at some nodes](docs/architecture.md#what-some-nodes-reach) | Yes | Yes, the same order and charges on 4,000 random graphs | Looks sound, not finished | No, a change is open |
| First-error scheduling, strictly in turn if wanted | Yes | No | No | No |
| Waiting and waking | Available | Random sessions of its requests | No | No |
| Something absent appears | In `compute` only | One real rule, twice: `watch::Ruled` replaced it with equal answers and memory, and [38 more lines](#a-trial-of-w17-on-qlm). QLM keeps its own | No | No |
| Budgets and cancellation | Available | No | No | No |
| Transactions and saved sessions | Available | No | No | No |
| Correcting an earlier step without running all of them | Wanted, not available. [`replay::Replay`](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#correct-an-earlier-step) did it until v0.7.7 | No | No | No |

Fewer implementations are not the aim by themselves. For each step, count the production lines that QLM loses, adapters included, next to memory, time and equal behaviour. Replacing both posting indexes saved none: they were a few lines over two library types already. The large gains can only come from whole subsystems, such as waiting, transactions and correcting an earlier step.

Four needs cut across that list. Each is done when it is measured, not when an API exists.

| Need | Today | Evidence wanted |
|---|---|---|
| Complete resource accounting | Operations, reads, declared cost, result bytes and edits are bounded, logically and physically. Comparing commits and preparing learned ones count too. Changes taken back are counted. [How soon a stop takes effect](docs/performance.md#how-soon-a-stop-takes-effect) is measured. A save [counts and bounds](docs/compute.md#memory-and-restarts) the bytes it writes, and a commit's size is known before it is published. [A ceiling on memory](docs/performance.md#a-ceiling-on-memory) works through `Budget::stop`, also while a session or an evolution is created or resumed | Budgets count neither saving nor the memory used while a call runs |
| Work that depends only on what changed | [Measured](docs/performance.md#one-small-change-in-a-graph-of-any-size) with synthetic blocks: a change among ten million uses takes about 0.1 ms, a refused one too. Later slots of a long row still move | The same on a large graph of QLM |
| Incremental persistence | ordered2 and saved sessions store changes. The format is experimental | The ordered2 qualification list, and QLM's own publication cost |
| Deferral on real requests | QLM's requests in random sessions, beside synthetic controls and small examples | QLM's own deferral, addressing and acquired-program controls |

**Waking in turn, and correcting the past.** These are two mechanisms in QLM. When a mention changes, the requests that wait on it are taken up once each, in order, and each sees what the one before it wrote. Inside [`undo::attempt`](docs/architecture.md#edits-in-place-that-can-be-taken-back) such a loop is already all or nothing, so little is left for an engine to take over there. But a corrected word, or a step that fails, makes QLM build its whole session again. **Correcting a step without running all of them stays a requirement.** Until v0.7.7, [`replay::Replay`](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#correct-an-earlier-step) ran again only the steps that a correction reaches. To use it, QLM's steps would have to report what they read and name new nodes after the step that made them, not by the next free number. That is not scheduled, and nothing else used the module, so v0.8 removed it. It comes back when a consumer has a concrete need, and v0.7.7 has the last implementation with its tests and example.

QLM's own waiting requests are one of the shared mechanisms. Chained wake-ups without polling or new input, and the same wake-ups after a restart, are available. On random sessions of QLM's requests both sides agree on what waits.

## What a change affects, and what may stand in for it

Consumers ask four questions: what does a computation depend on, how does it change, what can be reused, and may another computation stand in for it? Knotrail manages the answers. What a value means stays with the consumer. This is where each capability stands.

| Capability | Today | Gap |
|---|---|---|
| Tell a changed value from a changed reason | [`Dependence`](docs/compute.md#values-and-evidence) for each use, and `provenance` for each result | Reasons are still passed on to everything behind a change, even if nobody reads them |
| Tell eligibility from contribution | `is_candidate` and `select` decide what is read. The strength of a use is its weight. For the two to change apart, the choice needs an occurrence of its own | Closed: the [vote example](examples/vote.rs) shows both |
| See what a change did | `Trace` lists what was examined, ran, was reused or got a new provenance, and `spent` its cost | Closed for a [probe](docs/compute.md#trying-a-change), whose `effects` list every changed value |
| Ask what would happen | The CLI's `try` compares another plan and saves nothing | Closed: `Session::probe` and `Evolution::probe` apply any changes, report and take them back. The cost [follows what a change reaches](docs/performance.md#trying-a-change-and-taking-it-back) |
| See what a result rests on | `blockers` for what waits. The CLI's `explain` walks back from a result | Closed for one step back: [`Session::basis`](docs/compute.md#what-a-result-rests-on) lists every use, what it gave and whether the operation looked at it. The walk further back is still the consumer's |
| Let one computation stand in for another | [Contracts, trials and receipts](docs/substitution.md). Structure is judged by the engine, everything else by the consumer's contract | Closed: a contract can now say that the evidence is [insufficient, and why](docs/substitution.md). Such a replacement is never published |
| Keep results of different numerical execution apart | `Operations::version` covers it, so a result from another layout is never reused | Closed: [`Operations::methods`](docs/compute.md#which-method-made-a-result) names it for single operations, so one changed kernel runs only its own again and what follows |

**What is looked at counts, not only what is declared.** The engine notes which inputs an operation looked at. If only others change, the result is [kept without running](docs/compute.md#inputs-that-were-not-looked-at), and nobody has to declare anything.

Two things stay outside. Distances between results, such as direction, magnitude or distribution, are measured by the consumer's contract. And if results depend on how operations are batched, the batch must be part of what a consumer declares, because Knotrail runs operations one at a time.

Each gap is closed with an example that has nothing to do with language models: a vote with shared evidence, a spreadsheet and a logic circuit.

## Computational graph interoperability

Models and programs stored in other formats should be able to become Knotrail graphs. Each importer is its own crate that depends on Knotrail. **Nothing about transformers or any file format enters the core.** Importers for ONNX or SafeTensors could follow in the same way. **Nothing that is open in this section is planned for a release now.**

| Milestone | Deliverable | State |
|---|---|---|
| GN-003 | VINDEX3 import that refers to tensors where they are | Prototype in this repository, as [two crates](docs/importing.md). It imports real containers. Only small test programs have run on this engine |
| GN-004 | Direct GGUF import | Open. The file has no explicit graph, so the importer must rebuild it from the declared architecture |
| GN-005 | The same model through both routes | Open |
| GN-006 | Incremental execution, intervention and replay on this engine | Started outside this repository. See below. Durable replay is open |
| GN-007 | Conversion back, where the graph can be expressed | Open |
| GN-008 | RDF as a language for exchange, in a crate of its own that uses only the public API: Turtle, JSON-LD and N-Triples in and out. Standard RDF, and a published vocabulary that keeps identities, parallel connections, order and properties. Never lose one of these without saying so. No SPARQL, no reasoning and no triple store. Repositories remain the authority | An idea for research after v0.11 is taken up again. Not begun |

An earlier experiment imported Glimmer, with 1,334 operations and 1,645 ordered dependencies, as a 339 KB graph and copied no weights. GPT-2, Pythia 70M and Qwen3 0.6B were only listed as tensors, without operations, because their files declare no program. Running the compact format afresh did not finish in the time allowed.

A later study in LARQL, DECOMPILE-007, ran the last 166 operations of Glimmer on Knotrail 0.3.0 with the original weights, starting from a recorded intermediate state. All 202,048 outputs matched the reference bit for bit. Changing one connection changed the predicted token, and going back ran nothing. Its notes call this a partial qualification. The whole model from input tokens, sustained generation and resuming from storage are open. It did not use the importer above.

**Demonstration to aim for in Workbench:** open the model, change one connection, see which operations run and how the answer changes, then go back with none run. It needs the complete run first. Workbench already does this for [small live graphs](workbench/README.md#run-a-graph-yourself).

**Accepted when** equivalent graphs imported from different formats keep their declared behaviour, dependencies, provenance, interventions and replay under the same numerical contract. Qualify it on GPT-2, Pythia, Qwen3, Gemma 3 and Glimmer.

- Refer to external tensors by digest, offset and layout. Copy nothing that can be mapped.
- Say whether an import is a catalogue, declared, executable or qualified. Never claim a stage that was not checked.
- Refuse what an importer does not understand. Never guess an operation from a name.
- Keep identities stable from one import to the next.
- State the numerical method. Equal graphs can still differ in the last bits.
- Test malformed and truncated files as well as good ones.

Documentation, a tutorial, CLI and Workbench support belong to the milestone that makes each importer usable.

### Profiles

A model can be native, hybrid or a transformer, depending on how much of its graph is neural. A profile describes a graph. **It never selects another way to run it.** Consumers and importers assign it, and the core does not know it.

A tool could show which operations still need neural weights, which were replaced, on what evidence, and what each costs. Moving in either direction is [substitution](docs/substitution.md), so it needs the evidence that Goal 5 asks for.

## Beside the engine

Separate crates on the public API. The engine knows none of them. None is published before it is qualified.

| Crate | Purpose | First step |
|---|---|---|
| `knotrail-constraints` | Finite domains, all-different, equality, order and arithmetic, spread to a fixed point. Later guesses on a branch, and counting solutions | Sudoku as a consumer: a record of every step, a clue taken back completely and a contradiction that names its constraint |
| `knotrail-mcp` | Lets a language model remember, compute, wait, revise, explore and explain, on this machine over standard input and output | Persistent facts with their evidence |

This does not make Knotrail a general constraint solver, and a graph does not make a model's reasoning right. It makes it possible to repeat, question and correct it.

**The server** comes in four steps, each only with what has been qualified:

1. Create, observe, query, revise and explain.
2. Compute, wait and compute again.
3. Branch, constrain, check, compare and go back.
4. Shared graphs for several agents, with separate hypotheses and controlled publication.

A model cannot hand over Rust functions. The server therefore needs a small set of operations of its own, described as data: arithmetic, comparison, choice and aggregation, each with bounds. Everything a model sends is untrusted input, so every call has a budget.

**To find out:** does a small model with a persistent graph do better on Sudoku, arithmetic, deduction and corrected evidence than alone, with a chain of thought or with ordinary tools? Measure accuracy, tokens, time and recovery from wrong assumptions.

## Throughout

Two obligations apply throughout. Backup and restore from a pinned head must detect an incomplete chain after interruption or damage. An independent reader must reproduce the fixtures before any layout is called stable.

## Goal 4 acceptance test

Use a real QLM graph and QLM's own operations.

1. **Run** the graph and retain its results, dependencies and trace.
2. **Intervene.** Change one weight in a new revision.
3. **Recompute** only what depends on the change. The trace must name each operation that ran, each that was reused and why reuse was valid.
4. **Compare** with a cold reconstruction from storage in a fresh process. Every declared result must match bit for bit.
5. **Continue.** Apply further edits and new observations to both. They must still match bit for bit after every step, including results, pending work and refusals.
6. **Return** to the original revision and reproduce its original results.

Step 5 decides the test. A warm engine can match once while holding stale state that only shows on the next input. The sequence must therefore include:

- an edit that leaves the current output unchanged and alters a later one
- an edit to one of two identical connections
- an observation that makes a previously ineligible use eligible
- a failed or cancelled run, followed by a successful one

Also report operations, bytes read and time against the cold run. Reuse that costs more than recomputing is a valid finding and must be shown.

## Deferred

Distributed execution, replication and vector indexing are not planned for these goals. More import formats wait for a consumer that needs them. Any future server would be an optional consumer of the same embedded API.
