# Storage for v0.9: proposal

[Specification of today](specification.md) · [Bytes of ordered2](ordered2-format.md) · [Causes](causes.md) · [Acceptance register](acceptance.md)

**Nothing of this is built.** It is written to be reviewed first. v0.8.0 stays the reference for what came before. Where this page and the code disagree, the code of today is right about today.

## What it is for

1. A saved session opens without reading the whole graph or its whole history.
2. A graph and the session that goes with it are committed together.
3. Every file says what it is, which version it has and what a reader must understand.
4. There is one storage format. ordered1 goes, with a converter that stands alone.

v0.9 may break the saved format once. After that, a change has to go through the versions and features below.

## What stays as it is

**The objects of a graph keep their bytes.** Segments (`KTSEG003`), objects (`KTR2`) and chunks (encoding 1) are not touched, so every commit keeps its pin and packs can be taken over without rewriting them. Opening a pack already reads only its header. The slow part is the session, so the session is what changes.

## Contracts and their versions

Each has its own version. A change of one leaves the others alone.

| Contract | Says its version in | Now | v0.9 |
|---|---|---|---|
| Graph objects | The object and segment headers | 2, 3 | Unchanged |
| Repository | `knotrail_meta` | None | 1 |
| Saved session | `knotrail_session` | In a digest only | 4 |
| Cause | The first field of the cause | None | 2 |
| Receipt | Its first field | 2, 3 | 4, because it names causes |
| CLI JSON | `"format"` in every output | None | 1 for each command |

**Only the version of the cause is part of a cause.** A new repository layout, index or JSON field never makes a result unknown.

### Cause 2

One field comes before all others: tag 13, whose content is the text `knotrail.cause.2`. The [rules](causes.md) are otherwise the same. This changes every cause once, so results saved by v0.8 are not found again. They are a cache, and run again. A session also stores the version of its causes. If that is another one, opening says so instead of finding nothing silently.

## One file for graph and session

A repository is one SQLite database with its packs beside it. Saved sessions live in the same database. A separate archive file is no longer written.

**One transaction moves a branch head and saves the session that rests on it.** So a head ahead of its session can no longer come from a process that stopped between two files. Either can still be saved alone. Then the session row names the commit it follows, and opening reports when the branch has moved on.

### Who it is

`knotrail_meta` has one row:

| Column | Content |
|---|---|
| `format` | 1 |
| `lineage` | 32 random bytes, made when the repository is created. A backup keeps it |
| `copy` | 32 random bytes, made for each file. A backup gets its own |
| `state` | 0 while it is being made, 1 when it is complete. Set last |

SQLite's `application_id` is set too, so that another program's database is told apart before any table is read. A database with state 0 opens as **unfinished**. It is never presented as an empty or a shorter repository.

Two copies of one lineage can go different ways. The engine does not merge or order them. It can only say that they are two copies.

### Packs

`knotrail_pack` lists each pack with its pin, its length in bytes and its number of objects. The file is named after the database, the first 16 hexadecimal digits of `copy`, and the pin:

```text
graph.db.0123456789abcdef.<pin>.pack
```

It is looked for beside the database file that is really open, never by the path as the caller wrote it. Opening compares the length. Listing files that nobody needs looks only at names with this `copy`, so the packs of `graph.v2` or of a lost database are never offered for deletion.

### Heads

A head row holds the branch, the pin of its tip and the number of commits that the tip reaches. An audit counts them again.

## Features

`knotrail_feature` has a name, a version and one of three needs:

| Need | Whoever does not know it |
|---|---|
| `read` | Refuses to open, and names the feature |
| `write` | May read, and refuses to write |
| `none` | Ignores it |

Something of the last kind must be able to go stale without harm. So it names the state it describes, and a reader uses it only if that is the state it has.

Features of v0.9: `sessions` (write), `declared-index` (none). Reserved, and not built before a consumer needs it: `references` (read).

## A saved session

**The log is the truth. Everything else is derived from it and from the graphs,** and can be thrown away and made again.

### The log

`knotrail_log` holds what the consumer told the session, one entry for each accepted call, in order, never changed:

| Kind | Content |
|---|---|
| Observe | The new tick and its observed values |
| Observe late | A tick that exists, and a value for an occurrence that had none |
| Replace | Tick, occurrence, value |
| Withdraw, reinstate | Tick, occurrence |
| Revise | The commit from here on |
| Rebase | The commit an evolution starts from |
| Checkpoint, verified, cut | See [a long history](#a-long-history) |
| Contract | The one that holds from here on |

Each entry has a sequence number that counts from zero, and a digest over the digest of the entry before it, its number, its kind and its content. Probes and refused calls leave no entry.

- A save adds the new entries. Replacements are no longer written in full each time.
- **What was believed at the time can be worked out again:** the entries up to a number give the session as it was then. No second log is needed. This costs a computation and is not a stored answer.
- "Observe late" is for a target that arrives after its prediction. The call for it is a separate proposal. The format has room so that it need not change for it.
- The log grows with every call. See [a long history](#a-long-history).

### The session row

Name, format, version of its causes, the consumer's contract, number of entries and digest of the last one, number of ticks, branch if it follows one, and the commit for the next tick.

The **contract** is the digest of `Operations::version` and a new `Codec::version`. Today a value can be decoded by the wrong codec without anybody noticing. See [when the consumer's code changes](#when-the-consumers-code-changes).

### Derived tables

| Table | Key | Content |
|---|---|---|
| `knotrail_evidence` | Session, tick, occurrence | The log entry that counts now |
| `knotrail_tick` | Session, tick | The commit it ran on, where that differs from the tick before |
| `knotrail_placed` | Session, occurrence, first tick | Which result holds, see below |
| `knotrail_result` | Number, and found by cause | Cause, identity, last use, digest, and the value unless it was dropped |

A row of `knotrail_placed` says from which tick to which the same result holds: the first tick, the tick after the last one or "open", whether it is a value, pending or absent, the number of the result, its provenance if that differs from the cause, whether the occurrence reads an earlier tick, and a digest. The digest covers the cause as well, so a row that points at another whole result is noticed.

Values are a cache with a limit, as today. Over the limit a value is dropped, while its cause and identity stay as long as a row points at them, and go when no row does. So what reads it can still be checked without running it.

**Where there is no row, the result is in doubt.** That is what makes it lazy and what makes loss harmless:

- An occurrence nobody asked for needs no row, so the first tick of a graph marks nothing.
- When a result changes, the row before is closed at that tick. If the new row is lost, there is a gap and not an old answer.
- A row with a wrong digest counts as no row.

An older version of the whole database, put back by hand, is not noticed by this. It is a complete earlier state.

### Made again from the log

**With every derived table deleted, the log, the graphs and the consumer's code give the same session:** the same statuses, values, causes and provenances, and for an evolution the same commit at each tick. This is a condition with a test: delete the tables, open, settle, and compare with the session that was never cut.

It holds for deterministic operations only, which the consumer declares by its version. If a learned graph comes out with another commit than `knotrail_tick` names, that is refused with the tick and both commits. Neither is silently chosen. The learned commits themselves are in the repository, so they can be read even then.

### A missing result and a wrong one

| Case | What happens |
|---|---|
| Missing, dropped or never asked for | It runs again when needed |
| Bytes that do not match the digest of the row or value | As missing, and reported by the audit |
| A whole result in the wrong place | Its cause does not match the row, so as missing |
| A value that was wrong when it was saved, with a right digest | **No storage can notice this.** Only a cold run can. `Session::check` and the audit compare with one |

A cached value never enters the log by itself. The one place where results gain authority is a checkpoint, and only after it was [verified](#verifying-it).

## A long history

Going on after a restart never replays the log, because the derived tables are saved with it. Replay is needed when they are lost, when an old tick is asked for, or with other code. Three things keep that and the file bounded:

1. **Rows of old ticks can go.** The consumer says for how many ticks results stay placed. Older ones are then in doubt, which costs time if somebody asks, and no evidence.
2. **Old entries can be sealed.** A run of entries moves from the database into a pack of its own. Nothing is lost, and the database stays small.
3. **A checkpoint bounds the replay.** Reconstruction starts at the latest verified one and not at the first tick.

### What has authority

| Kind | Examples | Authority |
|---|---|---|
| Evidence | Observations, replacements, corrections, chosen commits | Always |
| Verified checkpoint | What a session was at one tick | Within the contract that it names |
| Derived | Results, rows, indexes, a checkpoint nobody has verified yet | None. It can be made again |

### What a checkpoint holds

- The number of the log entry it stands on, and the digest of the log up to there.
- The tick, the commit for the next tick, and for an evolution the base.
- The contract: version of the operations, of the codec, and a new pin for the numerical rules that the consumer declares.
- The evidence that still counts.
- Its **reach**: for how many ticks back, and for which occurrences, it holds results. That is at least everything that a use with a delay can read in this commit. The consumer can ask for more.
- Each of those results with status, value, cause and provenance. What is pending is stored as pending, with what it waits for. What is in doubt is settled first.
- The digest of the checkpoint before it, if there is one.

**Whatever changes later computation or learning must be in the graph, in the log or in a result.** That is the consumer's part of the contract, since the engine cannot see what is kept elsewhere. It includes learned relationships and weights, new operations, the conditions under which something applies, statistics that steer later decisions, work that is pending, and the state of a random generator. A cache whose loss changes only the time may stay outside.

One test finds most omissions: end the process, continue in a new one that is given only the repository and the code, and compare with the session that went on.

### Equal today is not enough

**A session that goes on from a checkpoint must behave from then on as the one that never stopped, in its results and in its refusals.** It may refuse where the other one answers for three reasons only, each with an error of its own:

1. The evidence that is needed was cut on purpose.
2. The contract is another one, and the caller has not chosen how to go on.
3. Damage was detected.

Any other difference is a fault of the engine, also a refusal that the uninterrupted session does not give. A budget counts here too: work that a checkpoint makes necessary, such as computing from the log, may exceed a budget that was enough before. So that work is reported apart, and the test compares refusals without a limit and with one that leaves this work out.

The hard case is a later edit that reads something outside the reach, for example through a longer delay than there was before:

| | Entries before it are there | They were cut |
|---|---|---|
| A read within the reach | From the checkpoint | From the checkpoint |
| A read outside it | Computed from the log | Refused, naming the tick and the cut |
| A change to an earlier tick | Computed from the log. This checkpoint and later ones are void | Refused in the same way |

An empty history is never put in the place of one that was cut.

This is a permanent condition with a test. Random sessions are continued from a checkpoint and beside it without one, and compared after every call: observations, edits, learned edits, pending results that arrive, corrections on both sides of the checkpoint, refusals, probes and rollback. Checkpoints are set right before and right after an edit that a result proposed. In some runs another process verifies an earlier checkpoint while the session learns, corrects its past or is killed.

### Verifying it

Making a checkpoint takes the results that hold, so it costs its reach and never a replay. Verifying it is a call of its own, which can run in another process **while the session goes on learning**:

- It computes from the checkpoint before, or from the start, with nothing taken from the cache, and compares every field.
- It reads only what never changes: log entries up to a number, commits by their pins, and the checkpoint by its digest. What the session does meanwhile is not seen.
- It ends in a receipt that names the digest of the checkpoint, the digest of the log up to there, the contract, the range it covered and the verdict. It says nothing about any later state.
- A session has one writer, so the verifier does not write into the log. The session admits the receipt with its next save, after comparing these digests with its own. Only then has the checkpoint authority. If a correction made the checkpoint void in the meantime, the receipt is refused.
- If a field differs, the receipt names it, and the checkpoint is never used.
- Compaction and a cut keep what a running verification needs, or it ends without a verdict. It never ends with a wrong one.

Running each operation once on its saved inputs would be cheaper, but a wrong input would pass. So that does not count as verified.

### Dropping and cutting

These are two calls with two names, and the audit reports them apart:

| | Drop | Cut |
|---|---|---|
| What goes | Derived state | Evidence before a verified checkpoint |
| Costs | Time, if somebody asks | Those ticks can never be computed again, changed or audited, and what was believed then is gone |
| Happens | At a limit that the consumer sets | Only when called, and only behind a verified checkpoint |
| Leaves | Nothing | An entry with the digest, the number of entries and the ticks that went |

## When the consumer's code changes

Opening with another contract than the saved one is refused, and names both. The caller then chooses:

| Choice | Meaning |
|---|---|
| Compute again | The new code runs over the whole log. Old results are not used. This is what a new `version` does today, but silently |
| Go on from here | Needs a checkpoint at the last tick, verified with the old code. Its values stand as the old code made them, and the new code computes what follows. The log says at which entry the contract changed. Ticks before are read only |

"Go on from here" is for a learner whose code is improved while its past stays what it was. If the codec changed too, the consumer has to translate the values, and the engine only refuses to guess.

## The declared index

After opening, a session has to know who reads an earlier tick, who can be found under a topic and who watches one. Today it asks the consumer about every occurrence. This index keeps the answers for one commit and one contract:

| Map | Key | Value |
|---|---|---|
| `D` | Occurrence | Longest delay, topics, watched topics. Only for those that have any |
| `T` | Topic (four words), had or watched, occurrence | Nothing |

The two are trees of chunks like those of the graph, under a root object that names the state and the contract. Keys may have six words here. An edited graph shares all chunks that did not change, so the index of the next commit costs what was edited. It is a pure function of the commit and the contract, so an audit can make it again and compare the root.

`Operations::version` therefore has to cover `delay`, `topics` and `watches`. The documents say so for the delay already. If it does not, a stale index gives wrong answers, exactly as a stale result does today. `Session::check` compares some of them.

## What opening does

1. Read `knotrail_meta` and the features. Refuse what is not understood.
2. Open the packs by their headers and compare lengths.
3. Read the session row and its last log entry. Compare the digest and the count.
4. Open the index for the commit and the contract, if there is one.

Then it is open. A result, an observation or a chunk is read when somebody asks, and checked then.

| | Today | Proposed |
|---|---|---|
| Open | Every use of the graph, every tick | The rows above, whatever the size |
| First demand for the last tick | All history behind it | Its own rows, if they were saved |
| First tick after opening | What it touches | The same, and the rows it needs |
| Save | New ticks and results, all replacements | New entries, results, rows, closed rows |
| Memory | Something for every occurrence | What was asked for |

Three costs remain:

- **Without an index** for this commit and contract, everything is read once, and the index is saved. The result of opening says which of the two happened.
- **A save writes more bytes for a tick than today,** since it also says where results hold. I expect about 60 bytes for each changed result, and again for the row it closes. The learner writes 624 bytes for about 25 results now, and would write a few thousand. This is an estimate, not a measurement.
- **Stopping early** needs the height of every occurrence. That is not stored, so switching it on after opening reads the whole graph, as today.

## What is checked when

| Damage | Noticed by |
|---|---|
| Another program's file, an unknown format or feature, an unfinished repository | Opening |
| A missing pack, or one of another length | Opening |
| A pack of the same length with other content | The first read of each object. Comparing its directory at opening would read 48 bytes for every object |
| An empty database, new or found, beside packs whose names begin with its own | Opening and creating. It is refused as lost, unless the caller says that it is meant |
| A session of another lineage, contract or cause version | Opening |
| The end of the log missing | Opening, by count and digest |
| Damage in a chunk, log entry, row or result | The first read of it |
| Damage in the middle of the log, wrong counts, rows that contradict the log, a wrong index | Audit |

A damaged log or graph is refused. Damage in anything derived costs time and never changes an answer, if it is noticed: the audit compares a sample or all of it with a cold run.

## Identity and references

An ID names an occurrence or a use within one graph. The engine does not promise that an ID is never used again after it was removed.

**Whatever leaves a graph is named by lineage, commit and ID.** The commit fixes which occurrence is meant, even if the ID was used again later. Whether two commits mean the same one can be answered by following the history between them. That costs the history and is a question to ask, not something stored in every occurrence: storing it would make equal graphs unequal.

This is a type in the API and no change of bytes. The reserved feature `references` would add a property of type 7 with those three fields, so that a graph can name something in another repository. The engine would keep it and never follow it by itself. That is all this version prepares for partitions. Two consumers were asked, and neither needs more today.

## From older files

`knotrail-convert` is a crate of its own that the engine does not depend on.

| From | To |
|---|---|
| ordered1 snapshot or journal | A repository, one commit for each revision. Slots and IDs stay |
| v0.8 repository | The same commits with the same pins. Packs are copied, not rewritten |
| v0.8 archive | The log. Values are taken over as bytes, so the consumer's codec is not needed. Results are left out and run again |

It writes a new file, never changes the old one, and compares both before it marks the new one complete. The engine itself refuses older files and names the converter.

A v0.8 archive holds the replacements that count, not the order in which they came. So the log it becomes gives today's answers, and not what was believed at the time.

### How ordered1 leaves

The engine loses about 840 lines. Another 420, the queries, are carried over. Each step leaves everything working:

1. Digests no longer belong to the `snapshot` feature, so ordered2 stands without it.
2. Queries and Cypher run on an ordered2 graph, compared with the old ones on random graphs.
3. The CLI gets its commands on ordered2, then the Workbench, its fixtures and the generated pages.
4. The converter, with old files kept as tests.
5. The old commands go. The CLI still recognises an old file and names the converter.
6. The modules, features and tests of ordered1 go.

Steps 1 and 2 touch no saved bytes. The converter is released only when the new layout is fixed.

What changes for users, and what does not:

- **A small graph stays one file.** A repository without packs is a single database. Its bytes are not canonical, so "the same graph" is shown by the commit and no longer by comparing files.
- **`root` becomes `commit`** in the output, and a commit can have several parents.
- **Readers of a target keep their order,** by owner and then by slot. ordered2 stores them by owner and ID of the use, so a query reads the owner's row to sort them. That costs more than today for owners with long rows.
- **Visits are charged as today,** so the same limit refuses the same query.
- **The object kind `I` stays.** It names the digest of whatever a graph was imported from.
- **A root of an old revision** is kept as a note beside the commit it became.

## Not part of this

- Distributed execution, replication and merging of copies.
- Several writers for one session. A save still refuses if somebody else saved since.
- A stored order for stopping early.

## What it must reach

The reviewer wrote the conditions before seeing this page. They are counts printed by one program for v0.8.0 and for v0.9, at 1, 10 and 100 million occurrences and at 200, 2,000 and 20,000 ticks. In short:

- Opening, the first demand, the first tick and the first save cost at most twice as much at the largest size as at the smallest: bytes read, instructions and memory of its own.
- Opening together with the first useful result is what is compared, so that work cannot move from one into the other.
- The same content takes at most 1.25 times the space of v0.8.0. **A session with small values in which everything is settled may miss this.** Then it is reported as missed.
- Four moments are reported apart, beside their sum: opening, the first demand, the first change to the past and the first save.
- **Growth with the number of events.** A learner runs for up to a million ticks. Reported are bytes for each observation, each learned edit and each checkpoint: as content, as size of the files, and as bytes really written to the drive. It must be a straight line. The factor is for the review to set.
- **An ordinary tick or save never replays history** because of a checkpoint. Making one and verifying one are measured by themselves.
- [Continuing from a checkpoint](#equal-today-is-not-enough) equals never having stopped.
- Every kind of damage above has a test, for opening or for the audit.
- Values, statuses and graphs equal those of v0.8.0 on the same random histories. Two places share a cause exactly where they did before.
- Somebody else writes a reader from the specification alone.

Not possible, and said before anything was measured: a complete older copy of a repository put back, or a write-ahead log cut at the end of a transaction, is a whole earlier state. Nothing inside the file can tell. A flipped bit in unused bytes may pass, since it changes no answer.

## Questions for the review

The owner asks for five to be challenged in particular: reconstruction from the log alone, missing against wrong results, a history without bound, opening that is really lazy, and code that changes.

1. Is one file right for graph and results? The cache can grow to its limit inside the repository, and a backup has to leave it out or carry it.
2. Is a closed row enough to make a lost row visible, or is there a loss that still shows an old answer?
3. Can a reader for a small file be written from this page and its byte tables? Those tables follow once the layout is agreed.
4. Can the conditions above be met by this layout?
