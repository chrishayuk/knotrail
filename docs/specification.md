# Knotrail specification

**Draft. This document promises nothing until v1.0 is released.** It says what v1.0 could promise, and how much of that is shown today. It was written for v0.8 and follows v0.9 and v0.10 where they changed it. Until v1.0, [what you can count on](adopting.md#replace-your-own-graph-structures) and the [changelog](../CHANGELOG.md) apply.

Parts 1 to 9, 12 and 14 describe what the code does, and each rule in them was found in the code or in a test. Parts 10 and 11, the levels in part 13 and every "proposal" are not rules yet and need a decision. The [conformance table](#13-conformance) names the evidence for each promise and says where there is none.

## 1. What Knotrail is

Knotrail is an embedded library in Rust that keeps computational graphs. It works offline. It keeps every revision of a graph, runs the operations that a consumer supplies, and runs again only what a change can reach.

- An **occurrence** is a node. A **use** is an ordered connection from the occurrence that reads to the one that is read.
- A **commit** is one revision of a graph, prepared in memory. It can then be published in a repository, or not. A **session** runs operations over one graph and keeps their results. An **evolution** is a session whose operations edit the graph.
- A **consumer** is the application that supplies operations and decides what values mean.

| Word | Meaning here |
|---|---|
| Row | The ordered uses of one occurrence |
| Edge, node | In names of the API, a use and an occurrence |
| Place | A tick and an id, which together name a result |
| Pass | One walk over the results in doubt. A call can need several |
| Topic | A kind and a key under which occurrences can be found, also by one that has no use of them |
| Probe | A trial on a session that leaves nothing behind |
| Store | The commits that a process can read. A **repository** keeps them in files |
| Object, segment, pack | A piece of a graph with its own digest, the bytes of one or more commits, and a file that holds exactly one segment |
| Branch, head, note | A name in a repository, the commit that it stands for, and bytes of the consumer kept with a publication |
| Evidence | In part 4, what was supplied from outside. In part 13, a test |

What it is not, and will not become by v1.0:

| Not included | Where it belongs |
|---|---|
| A server, or running one graph on several machines | An application on top of the library |
| Tensor kernels | The consumer's `Operations` |
| Model formats | Importers in [crates of their own](importing.md) |
| Learning rules | The consumer's `Evolve` |
| Proof of who wrote a file | The consumer keeps trusted pins elsewhere |

## 2. Public API boundary

This is the proposal for v1.0. Today the visitor is supported. For everything else see [what you can count on](adopting.md#replace-your-own-graph-structures).

| Part | Proposal for v1.0 |
|---|---|
| `Id`, `Pin`, `Error`, `pin`, `visit`, `ScoredRow` | Inside the promise |
| `ordered2`: `commit`, `merge`, `revert`, `diff`, `audit`, `verify_history`, `compact`, `load`, `Graph`, `Store`, `Repository` and the types they name | Inside, once the [open points](ordered2.md#before-this-can-replace-ordered1) are closed. The name can still change |
| `compute`: `Session`, `Evolution`, their probes, `Sessions`, `Options`, `Budget`, `Operations`, `Evolve`, `Codec`, `Refusal` and the types they name | Inside, once a consumer runs on it |
| `undo`, `rows`, `chain` | Inside |
| `linked`, `attributes`, `identity`, `acyclic`, `compact`, `names`, `postings`, `walk` | Inside, one by one, when each is [settled](adopting.md#replace-your-own-graph-structures) |
| `substitution` | Stays available, and can change with a minor release. It is outside the [v0.8 promise](api-0.8.md#everything-around-them) too |
| `query`, `cypher`, `ordered2::analysis` | Not decided |
| Importers, `knotrail-qualify` and Workbench | Outside |

The features are `digest`, `query`, `sqlite`, `ordered2` and `compute`. None is on by default, and without any the library has no dependencies.

Never promised: times, memory use, the figures of physical work, the wording of messages, and the output of `Debug`.

## 3. Identity and ordering

### Names

| Name | What it means |
|---|---|
| `Id` | A positive 64-bit number that the consumer chooses. It names one occurrence, or one use, within a graph. It means nothing in another graph |
| `Pin` | A SHA-256 digest that names exact content. It shows damage. It does not show who wrote something |
| `Handle` | A number for a node of an in-memory structure. It is never given again within one `Identities`, also after the node is gone |
| Commit | The pin of a revision with its parents, its graph and its changes |
| State | The pin of a graph alone, whatever its history |
| Slot | The position of a use in the row of its owner. It moves when a use is inserted or removed before it |

- **Equal graphs have equal states and can have different commits.** Going back to an earlier graph gives a new commit. An equal state is not permission for the consumer to use a result that was obtained under another commit. The engine does so only where the cause is the same.
- **Refer to a use by its id, never by its slot.** Uses that are equal in everything but their id stay separate.
- A use keeps its owner. Its target, weight, port and record can change under the same id. An id that is used in the parent graph is refused for a new use.
- A commit has at most 16 parents, all different. Changes are relative to the first.
- An unknown occurrence is an error. An occurrence without uses has an empty row. The two are never confused.

### Orders

| What | Order |
|---|---|
| Occurrences of a graph | Ascending id |
| Uses of an occurrence | Slot |
| Readers of an occurrence | Owner, then use id |
| Occurrences found under a topic | Ascending id |
| `visit` | Starts as given, then slots. Each second hop follows directly after its first |
| Edits that operations propose at one tick | Ascending id of the operation. A later edit of the same thing stands |
| Refusals of one pass | Tick, then id |

Nothing is sorted by weight, and equal uses are never merged. The formats do not store the order in which uses arrived.

## 4. Execution semantics

**Ticks.** Each `observe` makes one tick. A value observed belongs to that tick only. A use has a delay, which says how many ticks back it reads. A read before the first tick, or before the target existed, gives `BeforeStart`. A cycle of uses without a delay is refused.

**What a result depends on.** A result depends on:

- the version of the operations, the numerical rules if they are declared, and the method of this one if it names one
- its own declaration, and the declarations of its uses in order
- what each use reads, or why it reads nothing
- the value observed for it at this tick
- the topics that it watches, and what is found there

Their digest is the **cause** of the result. It also covers the ids of the occurrence and of its uses, so twins have different causes. If a result was replaced, the replacement takes the place of everything after the method. [How a cause is built](causes.md) gives every byte.

**Cause and provenance.** A use depends on the history of its target or on its value alone, as the consumer declares. The cause follows that declaration. The **provenance** always covers the whole history. So a result can keep its cause while its provenance changes.

**Evidence** is what was supplied from outside: observations, replacements and withdrawals. A withdrawal hides an observation and does not delete it.

**Pending.** An operation can wait for an observation, a use, a change of its declaration or a topic. Waiting is a result with a cause, not an error. What an operation says it waits for only explains the wait. It is asked again whenever something it could read has changed.

**The central rule. Equal current outputs never establish equivalent future computation.** An edit that changes no value today can change a later one. Results are therefore reused only if their cause is the same, or if the operation did not look at what changed. The engine never reuses one because an output looks equal, except where the consumer declared that a use depends on the value alone.

**Learning.** Edits proposed at a tick hold from the next tick on. All edits of a tick form one commit. If the past is changed, the later graphs that this affects are derived again.

**A result found to be wrong.** A receipt that finds a difference in a checkpoint is kept in the log of its session. From then on no session of the repository takes a result, a checkpoint or a learned graph from before for granted, after any restart. If the file cannot tell whether something still counts, it does not count. That costs computation, and never an answer. Knotrail knows only what a receipt has shown. Two sessions with different results for one cause are no refutation: neither result is kept.

**Determinism.** The same graph, evidence and operations give the same results, causes and learned commits. The number of workers, the schedule, what is cached, evaluation on demand and restarts change none of them. This holds only if the consumer keeps to its part:

- Each method is a function of its arguments and of what `version` names.
- `identity` covers every bit that any reader could use, hidden state included.
- A use depends on the value alone only if that is true.

`check` runs operations again and reports results that differ. It can show that a declaration is wrong. It cannot prove that all are right.

**On other machines.** Every stored integer and float has a fixed size and is little endian, whatever the machine. The [pinned history](../tests/pinned.rs), a [saved session](session-format.md) and the [causes](../tests/causes.rs) are compared on Linux with x86-64 and on macOS with arm64. Machines with 32 bits or big endian order, and Windows, were not tried. The consumer's own arithmetic can differ between machines, and then `version` or `method` has to say so. These can differ between two runs or machines: physical figures and times, the bytes of SQLite files, the names of unfinished files, the threads and the order in which the consumer's methods are called, and which refusal comes first in the [two cases below](#6-refusals).

## 5. Numerical contract

- Weights and properties of the type `Float` are IEEE 754 binary64. Infinities and NaN are refused.
- Properties of the types `Int` and `Uint` are exact integers of 64 bits, with and without a sign. They never pass through a float.
- Signed zero is kept, bit for bit. Two graphs that differ only in the sign of a zero are different graphs.
- **The engine does arithmetic on weights in one place.** `visit` gives a second hop the weight `(factor * a) * b`, in that order. It adds nothing up.
- `compute` never interprets a value. Every number in a result comes from the consumer.
- The operations of the command line tool, such as sums and products, belong to that tool.

**An accelerated operation** must declare, through `Operations::methods`, whatever can change its last bits: the kernel, the memory layout, the precision and the batch size. A result is reused only under the method that made it. What the method does not name, `version` must. If two methods agree only within a tolerance, they are different methods.

## 6. Refusals

**A refused call changes no result, no cause, no evidence and no graph.** The same call can be made again. This also holds if the consumer's code panics. There are two exceptions. `settle` and `demand` can keep results that they finished before, all of which hold. And a value must not panic when it is dropped: within a probe that can leave part of the trial behind.

| Refusal of `compute` | Meaning |
|---|---|
| `Graph` | The graph cannot be read, or an edit does not apply |
| `OtherGraph` | The session follows another graph |
| `Absent` | There is no such tick, occurrence or observation, or the result was released |
| `Stranded` | The new graph lacks an occurrence that was given a value |
| `Foreign` | An operation selected, or waits for, something that it does not have |
| `Redeclared` | An operation declares another delay, topic or watch than its [index](compute.md#opening-without-asking-the-consumer) says, so the operations changed and their version did not |
| `Unindexed` | Opening [needs an index](compute.md#opening-without-asking-the-consumer), and this says why there is none that can be used |
| `Cycle` | Uses without a delay form a cycle |
| `Limit` | A pass would examine more operations than the options allow |
| `Budget` | The call would need more than its budget, with the measure and the resource |
| `NoProgress` | A limit is too small for even one step of a call that can go on where it ended, with what the step needs. The same call with the same limit never helps |
| `Stuck` | The call needs a result and found no way to have it. This is a fault of Knotrail and never one of the call, so report it |
| `Doubtful` | The evolution learned from a result that was found to be wrong. Nothing changes until its graphs are learned again |
| `Stopped` | The caller stopped the call |
| `Operation` | An operation refused, with its id, the tick and its reason |

`Session::release` is an exception: with another graph it gives `Graph(Stale)` and not `OtherGraph`.

The errors of every layer:

| Error | Given for |
|---|---|
| `Unsupported` | An unknown format, layout or type of property. A merge with more than one best common ancestor |
| `Stale` | Something is not what was expected: a branch that has moved or a name that is taken. Look again before trying again |
| `Damaged` | Content that does not have its digest: a changed bit in an object, in the directory of a segment or in a note, or a segment under the pin of another one. Trying again does not help |
| `Unread` | A file or database behind a store could not be read. This says nothing about what is in it |
| `Invalid` | Values or bytes that no valid graph has: an id of zero, NaN, a use id given twice, a slot beyond the row, malformed bytes |
| `Missing` | An occurrence, target or commit that was asked for is not there, or a commit was never published where a published one is needed. Everything that could say so was read |
| `Incomplete` | The store lacks something that a graph or a saved session names, for example after a file was put back to an older copy. This says nothing about whether what was asked for exists |
| `Lost` | A result was let go, for example because of `Options::held_ticks`, or was lost with what was saved. It existed, and demanding it brings it back |
| `Limit` | A limit of the caller or of the format |

A `Failure` of a repository adds errors of files and of the database. A missing file is `NotFound`, a name that is in use is `AlreadyExists`, a file that holds something else is `Unsupported`, and a database that stays locked is an error of the database. `Failed` says why a session was not saved. `Unopened` tells what was wrong with the saved one from a refusal. An error tells its cause, but the wording is not promised.

**Which refusal is reported.** The first in the order of places, with any number of workers. There are two exceptions. `Schedule::OneByOne` can meet another one first. With several workers, a panic behind a refusal can come through in its place.

**What may still have happened:**

- Operations ran, and `spent` says what was charged.
- Results that were finished may stay in memory, within `Options::remembered`. They only make a later call cheaper.
- An evolution can leave commits in the store in memory. No branch names them.
- A saved result that was found damaged is counted, and the next save replaces it.
- A publication or compaction that ends early can leave a file that no repository names. `unreferenced` lists such files. A call that fails removes only packs that it has made itself, and none if the repository is damaged. A pack that was there before stays, whether a row names it or not.

## 7. Resource accounting

A budget holds for one call, with everything that the call wakes. The first call includes creating or resuming the session.

| Measure | Counts | Depends on caches |
|---|---|---|
| Logical | Every result that is established, whether it ran or was found | No |
| Physical | What was done on this machine | Yes |

The rules below are promised for logical work. Physical figures can change with any release.

Both count operations, reads, the cost that the consumer declares, bytes of results, and proposed edits.

| What | When it is charged |
|---|---|
| Operations and cost | Before a group of operations runs, for the whole group |
| Reads | Before looking |
| Bytes | After the run, and before the result is kept |
| Edits | When an editor has a result |

- **A logical bound refuses the same calls whatever is cached,** with any number of workers, whatever `Options::held_ticks` let go and after an opening. There is one exception: if the file does not tell what a limit had dropped, a call can be charged for more. It can then be charged for less only by what the opening itself established, from a checkpoint or by learning graphs again.
- What a call computes again because it was lost or let go counts as restoring, with a bound of its own.
- `Options::operations` bounds each pass and not the whole call.
- The caller can also stop a call. The engine asks before each step, and a running operation can ask too.

**Not covered:** memory, time, work inside the consumer's code beyond the cost it declares, and saving. `Sessions::with_most_written` bounds a save. `commit.segment()` gives the bytes of a commit's own part. That is no bound for a publication: `publish` also writes whatever the commit shares with something that was never published in this repository, such as an earlier trial.

**The goal for every release:** what a call costs follows from the work that it affects, and not from the age of the session, the size of the graph or the number of other sessions. Opening does not reach it yet, since it reads the whole log of the session, and so does the first save after it. [Limits on memory](compute.md#limits-on-memory) bound most of what a session holds, and not all of it.

### Limits

| What | Limit |
|---|---|
| Ids | 1 to 2^64 - 1. An occurrence and a use can have the same number |
| Labels, roles and names of properties | 1 to 255 ASCII bytes |
| One declaration | 65,536 bytes |
| Parents of a commit | 16 |
| Ports | 32 bits |
| Uses of one occurrence | 64 bits in the file, and what the machine can address |
| A commit published into the database, or one saved tick | What SQLite allows for one value, 1,000,000,000 bytes. Not tried. `publish_packed` writes to a file instead |
| Ticks, branches and notes | None stated |

A `limit` that a caller gives counts commits in `merge`, `revert`, `verify_history` and `compact`, and uses read in `analysis`.

## 8. Storage

| Format | Where it is specified | Holds |
|---|---|---|
| ordered2, with the magic `KTSEG003` | [Byte specification](ordered2-format.md) | Commits that share what did not change, with branches and merges |
| Repository | [Below](#files-of-a-repository) | ordered2 segments in an SQLite database and in packs |
| Saved sessions | [Byte specification](session-format.md) | Tables in the database of the repository |

ordered1, the format of version 0.8 and before, is [described](storage-format.md) for `knotrail-convert`, which alone reads it.

**What is canonical.** In ordered2 the four maps of a graph have exactly one form, so equal graphs have equal states. A segment that `compact` writes is a function of the commits it is given. The layout of an SQLite file is not canonical, and equal repositories can differ in their bytes.

**Verification.** There are several levels, and each says something different:

| Check | Shows |
|---|---|
| `Verify::Now` | Every object of a segment has its digest |
| `Verify::OnRead` | An object has its digest, each time it is read. Damage elsewhere is not noticed |
| `mount` | The same, the first time an object is read. The mapped bytes must not change after that. A damaged directory can hide an object, but never put another one in its place |
| `audit` | The indexes and references of one ordered2 graph are right |
| `verify_history` | Every commit back to the first follows from its changes |

### Files of a repository

For a database `F`:

| File | Holds |
|---|---|
| `F` | The tables below |
| `F-wal`, `F-shm` | Files of SQLite. The newest commits can be only here |
| `F.<copy>.<64 hexadecimal digits>.pack` | One segment, named after its pin in lower case. `<copy>` is 16 hexadecimal digits of the random number of this copy. `F` is the name of the file, not of a link to it |
| `F.<copy>.<process>-<n>.partial`, also with `-journal` | Unfinished work |

[The format](ordered2-format.md#repositories) describes every table and column. The pin of a note is the SHA-256 digest of its data.

### Versions and format numbers

| What | Its version |
|---|---|
| ordered2 | `KTSEG003` for a segment, `KTR2` for an object, encoding 1 for a chunk |
| Saved session | The name in its digest: `knotrail.compute.evidence.3`, or `evolution.3` |
| Receipt of a replacement | Format 4 is written. Formats 1 to 3 are read |
| Check of a receipt | Format 2 is written. Format 1 is read |
| Request to the C library | Format 1 |
| JSON of the CLI | `format`, now 1 |
| Cause and provenance | The first field: `knotrail.cause.2` |
| Contract of a consumer | Its first field: `knotrail.contract.1`. The [log of a session](session-format.md) stores it |
| Repository | Format 2, in `knotrail_meta`, and a version for each feature |

An unknown version is refused as `Unsupported`. Nothing guesses. If the bytes of ordered2 change before v1.0, the number in question changes with them.

### Trust

| Bytes from somebody else | Can they be read? |
|---|---|
| An ordered2 segment | Yes, with its pin and `Verify::Now`, then `verify_history` with a limit |
| An SQLite file, so a repository with its saved sessions | **No.** Nothing is promised about files that somebody made to do harm |
| A page from `knotrail` in HTML | Only if you would run its code. A page contains a script |

No check shows who wrote the bytes, or that a repository was not replaced by an older copy. For that, compare with a pin that is kept elsewhere.

## 9. Persistence and recovery

**A publication is acknowledged when `publish` returns.** The commit, its notes and the new head go into one transaction, also for a packed commit. It succeeds only if the branch is still at the first parent. Otherwise it is refused as `Stale`. A pack is written, flushed and renamed before the repository names it.

**A save is acknowledged when `save` returns.** Each save is one transaction. Evidence is kept in full. Results are a cache with a limit, so losing one costs time and never changes an answer.

| Written by | A stopped process | A power loss |
|---|---|---|
| `Repository` with `Durability::System` | Survives | On macOS the newest publications can be lost, and nothing from before the log was last moved to the database. Elsewhere it is like `Device`. **Only simulated** |
| `Repository` with `Durability::Device` | Survives | The device is asked to empty its cache. **Only simulated** |
| `Sessions` | Survives | As the durability of its repository says. **Only simulated** |

**What was tested by stopping processes:**

- A writer of a repository is killed 25 times while it publishes and compacts, with `System`. A run with `Device` was [made by hand](ordered2.md#measurements) and is not a test.
- A process that saves a session is killed 12 times. A learner is [killed while it saves](../qualify/tests/learner.rs) and goes on, bit for bit like one that was not.
- A backup is stopped at every system call that changes something, on macOS. The copy is complete or not there.

**Power loss was only simulated, and never tried on a device.** A [test](../tests/power_loss.rs) works out what a disk may hold after each call and opens all of it. [What it assumes, shows and leaves out](ordered2.md#a-simulated-loss-of-power) is written there. The table says what follows if the system and the device do what they are asked, not what was seen.

**A lost file is no success.** If the database, its `-wal` or its `-shm` was removed, renamed or replaced while it was open, publishing and saving a session give `NotFound`. A file that was overwritten in place is not noticed, and off Unix only a missing one is. [Seven defects](https://github.com/chrishayuk/knotrail/pull/76) in how storage failures were handled were fixed for v0.8, and each has [a test](../tests/repository_faults.rs).

**Creating and opening are apart.** `Repository::create` makes a new repository and refuses a file that holds something. `Repository::open` never creates one, and refuses a file that is something else, which keeps its content. `branch_at` starts a branch at any commit that was published. A file of saved sessions that v0.4 to v0.8 wrote is refused by name and stays as it was. `Repository::look` writes nothing, and creates no file beside the database either. It opens the file anew, so it sees what was published before. What a stopped process left and only a writer can put in order is refused.

**Recovery never makes the original state worse.** No maintenance operation, such as a compaction, the joining of segments or a repair, may turn a repository that can be recovered into one that cannot. In this order: preserve the evidence, never return a wrong result in silence, recover without being asked only where that is shown to be safe, refuse clearly otherwise, and document the procedure for that case. [What is guaranteed about damage](ordered2.md#what-is-guaranteed-about-damage) says how far this goes today. Tests of damage have to run on [past the point where maintenance runs by itself](../CONTRIBUTING.md#recovery-never-makes-it-worse).

**Recovery must never introduce incorrect knowledge into an unaffected session, including through shared computational results.** So recovery is tried with healthy sessions and evolutions in the same repository, which go on learning afterwards, as in [these tests](../tests/untrusted_results.rs).

To copy a repository, use `backup`, since the database file alone is not all of it. It never replaces anything: whoever wants a name that somebody else has or just took gets `AlreadyExists`. It needs a file system with hard links. Then compare the heads of the copy with pins kept elsewhere.

## 10. Compatibility policy

This is a proposal. None of it holds before v1.0.

| | Proposed promise from v1.0 on | Evidence today |
|---|---|---|
| **Source API** | Code that uses what is [inside the promise](#2-public-api-boundary) compiles and means the same in every 1.x release. New functions can come. Raising the oldest Rust version is a minor release and is named in the changelog | [One test](../tests/settled.rs) uses every function of the five settled modules. There is none for `ordered2` or `compute` |
| **Storage bytes** | Every 1.x release reads what any earlier 1.x release wrote, with the same pins. The bytes of a commit do not change within a format. A new format gets a new name, and old ones stay readable | An ordered2 [history](../tests/pinned.rs) kept since v0.5.2 is still written byte for byte. A [second reader](../scripts/ordered2_reader.py) agrees. The tables of a repository have no fixture |
| **Saved sessions** | Every 1.x release resumes what an earlier one saved, with the same evidence and causes. Cached results are found again. Going back to an older version is not promised | No 1.x release exists yet. What v0.4 to v0.8 saved is [refused](../tests/repository_format.rs). A [file of this format](../tests/data/session-4.db) is kept, and a [second reader](../scripts/read-log.py) in Python reads its log. Two causes are [pinned](../tests/method.rs), and [164 causes and provenances](causes.md) have a second reader |
| **JSON of the CLI** | Fields keep their name, type and meaning. New ones can come, so readers must ignore what they do not know. Ids stay strings. Errors go to the error stream with exit code 1 | [Tests](../cli/tests/lifecycle.rs) read many fields, and [one complete output](../cli/tests/data/live-status.json) is pinned. Every output has the field `format` |

**New reasons can come.** The types that say why something was refused, such as `Error`, `Failure`, `Refusal`, `Resource`, `Measure`, `Absent`, `Failed` and `Unopened`, are marked `#[non_exhaustive]`, so a `match` on them needs an arm for the rest. `Verdict` is not, because a new kind of verdict should make a consumer decide what it means. Structures that a caller fills in, such as `Options`, are not either. **A new field there is a change for a new major version,** unless `..Options::DEFAULT` becomes part of the promise.

A change to a cause or a pin breaks compatibility, even if the source still compiles. A wrong result is fixed also within 1.x, and the changelog says so.

## 11. Migration policy

This is a proposal too. The last paragraph says what exists today.

- **Migration is an act of the user.** No version rewrites a file only because it was opened. This holds today: a file is either in the present layout or refused.
- **The source of a migration between formats is never changed.** The target must be new.
- **A save is different.** It adds to the log of the session and rewrites its row, in one transaction. So the file holds the old state or the new one, and never a part of each. To keep the old state, keep a backup of the repository.
- **A migration is checked before it is relied on.** The new history is compared with the old one.
- **Before a major release drops a format, the last minor release before it can read it and write the next one.** Saved sessions follow the same rule.
- **What cannot be carried over is refused.**

Today this exists from ordered1 to ordered2, with [`knotrail-convert`](cli.md#files-of-earlier-versions), which also converts repositories of v0.4 to v0.8. Of ordered1 it turns each commit back into the bytes of its revision before it publishes it, and stops unless they are the same. The engine does not write ordered1. All sessions since v0.4.2 have one layout, so no save has to move one. Older ones are refused as `Unsupported` and stay in the file. To move one, resume and save it with v0.7.7. That was not tried with a file of such a release, because none was kept.

## 12. Extension boundaries

These are the traits that a consumer implements. The library cannot check most of these duties.

| Trait | What it must keep to |
|---|---|
| `Operations` | Every method is deterministic. `version` names the code and every outside resource. `numerics` names the numerical rules, or `version` covers them. `version`, `numerics` and `method` stay the same while a session is open. `identity` covers every bit that can be read. `select` and `waits` name only uses and topics of the operation itself. `cost` rests only on what the operation reads, since a logical bound rests on it. `select`, `waits` and `run` can refuse |
| `Evolve` | `edits` is deterministic and rests on what `identity` covers. `is_editor` is true for everything that can return an edit. The consumer chooses new ids |
| `Codec` | `encode` keeps every bit that `identity` covers. `decode` returns nothing for bytes that it does not understand. `version` changes whenever `decode` would read earlier bytes as something else |
| `ScoredRow` | Yields all eligible uses in order. Every error is reported when the row is obtained. A missing row is not an empty one |
| `Reversal` | An edit that fails or panics has changed nothing yet. Taking back does not panic |
| `Link`, `Related`, `Refers` | The answer depends only on the value. Setting a target changes nothing else |
| `Links` | Both directions show the same links, and `is_inside` agrees with the nodes given |
| `Dependencies` | Each existing node has one stable key. No existing node depends on a planned one |

Two duties belong to no trait. The bytes given to `mount` must not change. Files that `unreferenced` lists may be deleted only while nobody else is packing.

### What a faulty consumer can harm

| It cannot | It can |
|---|---|
| Break a stored graph. Every edit goes through the same checks, whoever proposes it | Propose valid edits that make no sense |
| Leave a session half changed by an error or a panic | Get wrong results, by a wrong `identity`, a wrong declaration or an operation that is not deterministic |
| Change evidence that was saved | Spoil the results that sessions share. They are found by their cause, so a wrong one is found again after a restart, and by every session in that repository with the same cause |
| Make a damaged saved result count. What is decoded must have the stored identity | Get the results of old code, by changing code and not `version` |

The second and fourth points on the right follow from the code and were not tried. Nobody has looked for ways in which a faulty consumer can make the engine itself panic, or never return. An operation that never returns blocks its call. The library has no `unsafe` code. The [C library](bindings.md) has some, in one file.

The consumer's code can be called from several threads. The engine cannot interrupt a running operation, so a long one should ask `Call::is_stopped` now and then.

## 13. Conformance

### Levels

This is a proposal. An implementation, or a consumer, could claim each of these alone:

| Level | It has to | Decided by |
|---|---|---|
| ordered2 reader | Accept the [pinned history](../tests/data/ordered2-history.seg) and judge the forged ones as the engine does | [The check script](../scripts/check-ordered2.py) |
| Causes | Give every cause of [the fixture](../tests/data/causes.json) | [The Python reader](../scripts/check-causes.py) |
| Engine | Equal a cold run and a plain recursion after random changes | The tests under [execution](#execution) |
| Consumer | Keep the duties of [part 12](#12-extension-boundaries) | [The qualification suite](../qualify/tests/schedule.rs), in part |

- **Proven:** an automatic test in this repository shows it, for the cases that it covers. It is not a mathematical proof, and it does not say that a consumer uses it. The [acceptance register](acceptance.md) says which capabilities an independent consumer has demonstrated.
- **Independent**, of a reader in these tables, means separate code that works from the written format. The readers were made in this project.
- **Partly:** a test shows some of it. The last column says what is missing.
- **Not yet:** there is no automatic evidence on this branch.

Each named test was read for this draft. The [check script](../scripts/check.sh) runs all of them, except the [simulated loss of power](ordered2.md#a-simulated-loss-of-power), which is run by hand.

### Identity, order and numbers

| Promise | Evidence | Status |
|---|---|---|
| Equal graphs have equal states and separate histories | [`edited_state_equals_the_same_graph_built_fresh`, `equal_state_does_not_merge_histories`](../tests/ordered2.rs) | Proven |
| Equal uses stay separate when they move or change | [`identical_uses_keep_separate_identities_across_moves`](../tests/ordered2.rs), [`identical_connections_are_edited_and_traced_separately`](../tests/compute_changes.rs) | Proven |
| A `Handle` is never given again | [`undo_restores_values_index_and_order_and_never_gives_an_id_again`](../tests/attributes.rs) | Proven |
| `visit` keeps its order and multiplies in its order, by bits | [`every_four_slot_binary_wiring_matches_ordered_products`](../tests/order.rs) | Proven |
| Nothing is fetched after the first error of `visit` | [`observer_failure_blocks_fetch_and_missing_rows_propagate`](../tests/order.rs) | Proven |
| Occurrences come by id and uses by slot | [`the_bytes_of_a_history_stay_the_same`](../tests/pinned.rs) compares a listing | Proven |
| Readers come by owner, then use id | [`readers_come_by_owner_and_then_by_use`](../tests/ordered2.rs) | Proven |
| Edits of one tick apply in the order of their editors | [`rival_edits_apply_in_the_order_of_their_editors`](../tests/evolution_edits.rs) | Proven |
| Signed zero survives, infinities and NaN are refused | [`typed_properties_are_canonical_and_block_a_lossy_export`, `refused_edits_name_the_reason_and_prepare_nothing`](../tests/ordered2.rs) | Proven |
| A result is reused only under its method | [`another_method_runs_its_own_operations_again_and_what_follows`](../tests/sessions_methods.rs) | Proven |
| Accelerated operations state their numerical contract | [The contract](bindings.md#a-contract-for-accelerated-operations), tried with [two ways to add on the processor](../bindings/python/tests/test_methods.py) | Partly. No real accelerator was used |

### Execution

| Promise | Evidence | Status |
|---|---|---|
| Results, causes and provenance equal those of a cold run | [`long_random_histories_match_cold_runs_after_every_step`](../tests/compute.rs) | Proven |
| Causes and provenance have exactly the bytes that are specified | [`causes_are_those_of_the_fixture`](../tests/causes.rs), and [a reader that knows only the page](../scripts/check-causes.py) | Proven for the 164 of two fixtures, which use every field. The reader runs in the check script |
| An edit without a visible effect still changes the future | [`an_edit_without_visible_effect_still_changes_the_future`](../tests/compute_changes.rs) | Proven |
| Provenance changes where a cause may stay | [`an_exchange_that_changes_no_value_stops_where_values_are_all_that_counts`, `an_audit_runs_when_only_the_evidence_changed_and_others_do_not`](../tests/compute_changes.rs) | Proven |
| An input that was not looked at causes no run | [`a_result_kept_because_nothing_it_saw_changed_equals_a_new_one`](../tests/unread.rs) | Proven |
| A cycle without a delay is refused, and one with a delay runs | [`undelayed_cycles_are_refused_and_delayed_ones_run`](../tests/compute_changes.rs) | Proven |
| Waiting, waking and withdrawal equal a cold run | [`random_waiting_histories_match_cold_runs_and_plain_recursion`](../tests/defer.rs) | Proven |
| Conclusions about topics, also empty ones, equal a cold run | [`random_edits_give_what_a_cold_run_and_a_plain_recursion_give`](../tests/topics.rs) | Proven |
| Learned graphs and commits equal a cold run | [`random_learning_histories_match_cold_runs_and_plain_recursion`](../tests/evolution.rs) | Proven |
| An edit holds from the next tick on | [`an_edit_holds_from_the_next_tick_and_never_before`](../tests/evolution.rs) | Proven |
| The number of workers changes nothing that can be seen | [`the_number_of_workers_changes_nothing_that_can_be_seen`](../tests/evolution.rs), [`caches_and_workers_change_physical_work_only`](../tests/budget.rs) | Proven |
| Both schedules give the same causes and logical figures | [`both_schedules_run_and_charge_the_same`, `one_by_one_nothing_is_asked_about_a_later_operation`](../tests/first_error.rs) | Proven |
| Stopping early changes no result, cause or provenance | [`stopping_early_changes_nothing_but_what_is_looked_at`](../tests/early_stop.rs) | Proven, for sessions. An evolution cannot do it |
| A probe leaves nothing behind | [`a_probed_session_never_differs_from_one_that_was_not_probed`](../tests/probe.rs), [`a_probe_learns_what_a_cold_run_would_and_leaves_nothing_behind`](../tests/evolution_probe.rs) | Proven |
| `check` names a wrong declaration | [`a_use_that_needs_more_than_the_declared_value_is_named`, `a_change_from_outside_shows_without_a_suspect_use`](../tests/check.rs) | Proven |

### Refusals and resources

| Promise | Evidence | Status |
|---|---|---|
| A refused call changes nothing and can be repeated | [`a_refused_pass_changes_nothing_and_can_be_retried`](../tests/compute_changes.rs), [`a_call_ends_at_every_smaller_budget_and_fits_the_exact_one`](../tests/budget.rs) | Proven |
| A call can be stopped wherever the engine asks | [`a_call_can_stop_at_every_point_and_then_be_repeated`](../tests/budget.rs) | Proven |
| A panic in the consumer's code changes nothing | [`a_panic_anywhere_leaves_a_session_as_it_was`, `a_panic_on_any_of_several_workers_leaves_a_session_as_it_was`](../tests/panics.rs), [`a_panic_anywhere_leaves_an_evolution_as_it_was`](../tests/evolution_panics.rs), [`a_panic_leaves_what_is_saved_as_it_was`](../tests/sessions_kept.rs) | Proven for a session at every call, with one worker and with four, and for an evolution |
| The first refusal is reported, with any number of workers | [`nothing_is_asked_after_the_first_refusal`, `a_bound_on_reads_gives_the_same_answer_with_any_number_of_workers`](../tests/first_error.rs) | Proven |
| Refused edits prepare nothing | [`refused_edits_name_the_reason_and_prepare_nothing`](../tests/ordered2.rs) | Proven |
| A refusal says what was wrong and where, `waits` included | [`what_is_not_there_is_named`, `an_operation_that_cannot_say_what_it_waits_for_refuses_the_change`](../tests/refusals.rs), [`waiting_for_a_use_of_somebody_else_is_refused`](../tests/defer.rs) | Partly. No test meets `Absent::Result` |
| An error names its cause, and only once | [`a_failure_names_its_cause_once`](../tests/errors.rs) | Proven |
| A logical bound does not depend on caches or saved results | [`caches_and_workers_change_physical_work_only`, `after_the_first_settle_an_opened_session_is_refused_as_if_it_never_stopped`, `what_a_limit_dropped_is_no_logical_work_of_a_call`](../tests/budget.rs) | Proven |
| Work that does not fit does not start | [`work_that_does_not_fit_never_starts`](../tests/budget.rs) | Proven |
| Creating and resuming are bounded | [`creating_a_session_can_be_bounded_and_stopped`, `creating_an_evolution_can_be_bounded_and_stopped`, `deriving_saved_graphs_again_can_be_bounded_and_repeated`](../tests/budget.rs) | Proven |
| A save that would write too much writes nothing | [`a_save_that_would_write_too_much_changes_nothing_and_can_be_repeated`, `a_save_counts_what_the_database_got`](../tests/sessions_kept.rs) | Proven |

### Storage

| Promise | Evidence | Status |
|---|---|---|
| ordered2 bytes and pins stay the same | [`the_bytes_of_a_history_stay_the_same`](../tests/pinned.rs), [`stored_identities_are_pinned`](../tests/ordered2.rs) | Proven |
| An independent reader accepts and refuses the same histories | [Forged histories](../scripts/check-ordered2.py), then `both_readers_judge_forged_histories_alike` in [the pinned tests](../tests/pinned.rs) | Proven, by the [check script](../scripts/check.sh) and not by `cargo test` |
| Every changed byte of a segment is refused | [`every_changed_byte_is_refused_before_or_during_use`](../tests/ordered2.rs) | Proven |
| A damaged mounted segment never gives another answer | [`mounted_segments_refuse_damage_and_never_substitute`](../tests/ordered2.rs) | Proven |
| Compaction is canonical and keeps identities | [`an_edit_shares_almost_everything_and_compaction_is_canonical`](../tests/ordered2_load.rs), [`compaction_keeps_identities_branches_and_later_publications`](../tests/ordered2_recovery.rs) | Proven |
| What reaches what, the shortest way and the order equal plain searches | [`random_graphs_agree_with_plain_searches_at_every_limit`, `a_cycle_is_named_without_what_only_leads_to_it`](../tests/analysis.rs) | Proven |
| Merges refuse what overlaps | [`merges_keep_both_parents_and_refuse_overlap`](../tests/ordered2.rs) | Proven |
| A graph larger than memory can be used | [By hand](ordered2.md#measurements), one run of each step: read, walked, edited and recovered within 2 GB of a 7.4 GB file. After a kill the rows that were edited were compared, since a full audit needs more, 3.2 GB of its own | Partly |

### Persistence, compatibility and extension

| Promise | Evidence | Status |
|---|---|---|
| Stale writers are refused, and a branch moves in one step | [`branches_publish_atomically_and_refuse_stale_writers`](../tests/ordered2.rs) | Proven |
| Whatever is published can be read from the files alone | [`any_mix_of_trials_and_publications_can_be_read_elsewhere`](../tests/ordered2_complete.rs) | Proven |
| An acknowledged publication survives a killed process | [`killed_writers_leave_a_complete_acknowledged_history`](../tests/ordered2_recovery.rs) | Partly. Proven with `System`, by hand with `Device` |
| An acknowledged save survives a killed process | [`a_killed_process_loses_no_saved_tick`](../tests/sessions_process.rs) | Proven |
| Anything acknowledged with `Device` survives a power loss | [A simulation](../tests/power_loss.rs), run by hand. No real device | **Partly** |
| Changed evidence is refused, and a damaged result runs again | [`a_changed_or_missing_entry_of_the_log_is_refused`](../tests/sessions_kept.rs), [`an_opened_session_runs_only_what_the_file_lost`](../tests/compute.rs) | Proven |
| A backup is complete, and a missing pack is noticed | [`a_backup_is_complete_and_independent`](../tests/ordered2_recovery.rs), [`a_backup_is_complete_or_not_there_wherever_the_process_stops`, `a_backup_that_failed_can_be_made_again`](../tests/repository_faults.rs) | Proven. Stopping it at every step is tried on macOS with arm64 only |
| A write or save that nobody can find is no success | [`a_write_that_nobody_can_find_is_no_success`, `a_save_that_nobody_can_find_is_no_success`](../tests/repository_faults.rs), [`a_write_into_a_lost_log_is_no_success`, `a_file_lost_during_a_write_is_noticed`](../tests/repository_paths.rs) | Proven on Unix. Elsewhere a replaced file is not noticed |
| Two that pack at once in one process do not mix their files | [`two_that_publish_packs_in_one_process_do_not_mix_their_files`, `publishing_and_compacting_in_one_process_do_not_mix_their_files`](../tests/repository_faults.rs) | Proven |
| A learner goes on after it was killed, and equals one that was not | [`all_ten_steps_of_goal_six`](../qualify/tests/learner.rs) | Partly. The learner is synthetic, and the test needs luck with timing. On a busy Mac 4 of 5 runs ended because no process was killed at the moment wanted. None found a wrong result |
| A save after a restart writes only what is new | [`a_later_save_writes_only_what_is_new`](../tests/sessions.rs) | Proven |
| For a repository: opening never creates a file, creating never touches one that holds something, and a foreign file is refused | [`a_mistyped_path_is_an_error_that_names_it_and_leaves_no_file`, `other_files_are_refused_and_stay_as_they_were`, `a_repository_is_created_once_and_its_content_outlives_a_second_try`](../tests/ordered2_open.rs) | Proven |
| Reading only leaves no trace, and shows what was published | [`reading_changes_nothing_when_closed_and_after_a_stop`, `a_publication_meanwhile_is_not_missed`, `a_killed_writer_leaves_what_can_be_read_or_is_named`](../tests/ordered2_read_only.rs) | Proven on Linux and macOS, the killed writer only on macOS. [Not true on Windows](ordered2.md#on-windows) |
| What a stopped process left and only a writer can put in order is refused by name | [`a_log_without_content_is_none_and_one_without_index_is_refused_at_once`, `a_rollback_journal_left_by_a_stopped_process_is_named`](../tests/ordered2_read_only.rs) | Proven |
| Notes are kept with every publication, and none with a refused one | [`notes_are_kept_with_a_packed_commit_too`](../tests/ordered2_open.rs) | Proven |
| A branch starts at any published commit and at nothing else | [`a_changed_past_goes_on_beside_the_one_that_was`, `a_commit_that_was_never_published_starts_no_branch`](../tests/ordered2_branch.rs) | Proven |
| Source code keeps compiling | [The settled interface](../tests/settled.rs) | Partly. Five modules, of which two become private |
| A repository written by an earlier release can be read | [`the_bytes_of_a_history_stay_the_same`](../tests/pinned.rs) | Partly. A segment is kept, but no repository file |
| A session opens only under the version, the numerical rules and the codec that it was saved with | [`another_contract_is_refused_by_name`, `two_codecs_have_a_result_each`](../tests/sessions.rs), [`another_version_or_other_numerical_rules_are_refused_by_name`](../tests/sessions_kinds.rs) | Proven, and [for the log](../tests/log_evolutions.rs) |
| A file that v0.4 to v0.8 wrote is refused by name and left in place | [`saved_sessions_of_older_versions_are_refused_by_name`](../tests/repository_format.rs) and the tests beside it | Proven for a repository of v0.4.2 and for sessions of v0.4.2 and v0.7.7. No file of another release is kept |
| The CLI's JSON keeps its fields | [`a_whole_status_stays_as_it_was`](../cli/tests/live.rs), [the lifecycle](../cli/tests/lifecycle.rs) | Partly. `demo`, `query` and `live status` are compared whole. Of the others only some fields are checked |
| ordered1 files of v0.8.0 are converted, and queries on them answer as before | [`a_journal_becomes_one_commit_for_each_revision`, `queries_answer_as_version_0_8_0_did`](../convert/tests/convert.rs) | Proven for one journal and two files that v0.8.0 wrote |
| A consumer's mistakes are noticed by the qualification suite | [`mistakes_of_a_consumer_are_noticed`](../qualify/tests/schedule.rs) | Partly. Four kinds of mistake |
| Edits taken back leave a structure as it was | [`an_error_after_any_edit_restores_everything`, `every_limit_either_suffices_or_changes_nothing`](../tests/undo.rs), [`a_transaction_is_restored_at_every_limit`](../tests/linked.rs) | Proven |
| A program outside Rust runs the same fixture | [`test_python_and_rust_print_the_same_and_so_does_a_cold_run`](../bindings/python/tests/test_acceptance.py), [`test_the_pinned_history_reads_and_builds_the_same`](../bindings/python/tests/test_conformance.py) | Proven by [a script of its own](../bindings/check.sh), which CI runs and `check.sh` does not. The program is part of this repository, so this shows no consumer |
| It works on Windows | [What has to work there](../tests/windows.rs). The checks of a change run on Linux and macOS | Not yet. [What is known](ordered2.md#on-windows) |

## 14. Known limits

- **Power loss is only simulated.** See [persistence](#9-persistence-and-recovery).
- **Digests do not show who wrote something,** and an older copy looks valid. See [trust](#trust).
- **Nothing notices when a use id is used again** after it was removed in an earlier commit. The consumer has to avoid it.
- **The engine believes the consumer.** A wrong `identity` or a wrong declaration gives wrong results, and only `check` or the qualification suite can show it.
- **Memory grows with the ticks of a session,** by 128 to 165 bytes for each after opening and 319 to 337 while it opens, measured with 10,000 ticks and all [limits](compute.md#limits-on-memory) set. A call also notes each result that it reaches, 53 bytes for each tick in one measured correction, and what it reads of the graph that it is given stays until it ends.
- An evolution cannot stop early where values stay the same, and neither can a session under a logical budget.
- One writer at a time publishes to a branch. The others are refused and have to try again.
- The roadmap calls resource accounting a prototype. The rows above show what it does today, not that its rules are final.
