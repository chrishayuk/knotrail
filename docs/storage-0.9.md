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

**The objects of a graph keep their bytes.** Segments (`KTSEG003`), objects (`KTR2`) and chunks (encoding 1) are not touched, so every commit keeps its pin and packs can be taken over without rewriting them. Opening a pack already reads only its header. What is slow is the session, and a long row of small segments.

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

One field comes before all others: tag 13, whose content is the text `knotrail.cause.2`. The [rules](causes.md) are otherwise the same. This changes every cause once, so results saved by v0.8 are not found again. They are a cache, and run again. A session also stores the version of its causes. If that is another one, opening uses no saved row, and everything runs again. The row of the session says which version it was.

## One file for graph and session

A repository is one SQLite database with its packs beside it. Saved sessions live in the same database. A separate archive file is no longer written.

**One transaction moves a branch head and saves the session that rests on it.** So a head ahead of its session can no longer come from a process that stopped between two files. Either can still be saved alone. Then the session row names the commit it follows, and opening reports when the branch has moved on.

### Who it is

`knotrail_meta` has one row:

| Column | Content |
|---|---|
| `format` | 2. Format 1 was only in development versions |
| `lineage` | 32 random bytes, made when the repository is created. A backup keeps it |
| `copy` | 32 random bytes, made for each file. A backup gets its own |
| `state` | 0 while it is being made, 1 when it is complete. Set last |
| `digest` | Covers all of this, the features, the packs and `knotrail_sum`, which says what the tables that name things have to hold. See [the seal](ordered2-format.md#the-seal) |

SQLite's `application_id` is set too, so that another program's database is told apart before any table is read. A database with state 0 opens as **unfinished**. It is never presented as an empty or a shorter repository.

Two copies of one lineage can go different ways. The engine does not merge or order them. It can only say that they are two copies.

### Packs

`knotrail_pack` lists each pack with its pin, its length in bytes and its number of objects. A pack is complete and flushed before the transaction that lists it. One that was never listed is harmless, and is reported and not removed by itself. The file is named after the database, the first 16 hexadecimal digits of `copy`, and the pin:

```text
graph.db.0123456789abcdef.<pin>.pack
```

It is looked for beside the database file that is really open, never by the path as the caller wrote it. Opening compares the length. Listing files that nobody needs looks only at names with this `copy`, so the packs of `graph.v2` or of a lost database are never offered for deletion.

### Small segments

Today every commit adds a segment to the database, and opening reads all of them. After 20,000 commits that is the whole learned history. So segments are kept in levels: 16 of one level are joined into one of the next, in the transaction that adds the sixteenth. Opening then reads the headers of at most 15 for each level, about 60 after 20,000 commits. A segment above a set size is a pack. Every object is written once for each level, about four times over 20,000 commits, and this counts as write amplification. Joining keeps every object. Only compaction drops what nothing names.

**What counts as named:** branch heads, the commits of every session and of every checkpoint. So a learned commit that is on no branch survives compaction.

**Compaction decides what goes inside its last write transaction.** Another writer can begin to use an old commit, or an object with the same content as garbage, while the pack is written. So heads, sessions and checkpoints are read again there, and nothing is dropped that they need.

### Heads

A head row holds the branch, the pin of its tip and the number of commits that the tip reaches. An audit counts them again.

### What one file means

- **Backup.** By default it leaves out what can be made again and keeps graphs, logs and checkpoints. The first tick after restoring then costs more. Carrying everything is a choice.
- **Giving a graph away.** A copy of the file holds every value the consumer ever observed. A copy without sessions is a call of its own, and the guide says so.
- **Writers.** A save first commits the log, the head and the commits, in one short transaction. Results follow in further ones of a bounded size, which is safe because a missing result is only in doubt. **Rows that an entry puts in doubt are closed or removed in the first transaction, with the entry.** Only additions may follow. The session row also says up to which entry the derived tables are in step. If that is not the last one, opening uses none of them before it has applied the doubt of the entries after it. In between, others can publish. Whoever finds the file locked waits for a time the caller sets, and is then refused.
- **Durability.** The first transaction is flushed as the repository was opened for. The others need no flush of their own.
- **Size.** SQLite keeps pages it no longer needs for later use. The file keeps its largest size until it is rebuilt.

## Features

`knotrail_feature` has a name, a version and one of three needs:

| Need | Whoever does not know it |
|---|---|
| `read` | Refuses to open, and names the feature |
| `write` | May read, and refuses to write |
| `none` | Ignores it |

Something of the last kind must be able to go stale without harm. So it names the state it describes, and a reader uses it only if that is the state it has.

Features of v0.9: `sessions` (write), `declared-index` and `order-index` (none). Reserved, and not built before a consumer needs it: `references` (read).

## A saved session

**The log is the truth. Everything else is derived from it and from the graphs,** and can be thrown away and made again.

### The log

`knotrail_log` holds what the consumer told the session, one entry for each accepted call, in order, never changed:

| Kind | Content |
|---|---|
| Begin | Lineage, name of the session, whether it is a session or an evolution, contract and commit. Always the first |
| Observe | The new tick and its observed values |
| Observe late | A tick that exists, and a value for an occurrence that had none |
| Replace | Tick, occurrence, value |
| Withdraw, reinstate | Tick, occurrence |
| Revise | The commit, the first tick that runs on it, and optionally a reason |
| Rebase | The commit an evolution starts from |
| Checkpoint, verified, cut | See [a long history](#a-long-history) |
| Contract | The one that holds from here on |

Each entry has a sequence number that counts from zero, the commit that the call led to, and a digest over the digest of the entry before it and all of these. Probes and refused calls leave no entry.

- Because the first entry names the session, a log put under another one does not fit its own digests.
- Because each entry names the commit it led to, a graph that comes out differently when computed again is noticed at that entry, even with every other table gone.
- A save adds the new entries. Replacements are no longer written in full each time.
- **What was believed at the time can be worked out again:** the entries up to a number give the session as it was then, **with the code of that time**. The entries say which contract held, and another one is refused instead of answering for it. This costs a computation and is not a stored answer.
- "Observe late" is for a target that arrives after its prediction. It is a change to the past, in cost and in effect. The call for it is a separate proposal. The format has room so that it need not change for it.
- The log grows with every call. See [a long history](#a-long-history).

### The session row

Name, format, version of its causes, the consumer's contract, number of entries and digest of the last one, number of ticks, longest delay at any tick, branch if it follows one, the commit for the next tick, and for each derived table the number of rows that count and their combined digest. A consumer can ask for the number of entries and the digest of the last save, so that after a process died while saving it knows which of its calls count.

The combined digest is a sum of the digests of the rows, so a save changes it by what it adds and takes away. It finds damage. It is no protection against somebody who forges rows.

The **contract** has three parts, stored apart: `Operations::version`, a new `Codec::version`, and a new pin for the numerical rules that the consumer declares. Today a value can be decoded by the wrong codec without anybody noticing. See [when the consumer's code changes](#when-the-consumers-code-changes).

### Derived tables

| Table | Key | Content |
|---|---|---|
| `knotrail_tick` | Session, tick. **One row for every tick** | The commit it ran on, the entry that observed it, each correction that counts with its entry, and a digest |
| `knotrail_placed` | Session, occurrence, first tick | Which result holds, see below |
| `knotrail_result` | Number, and found by cause | Cause, identity, digest, and the value unless it was dropped |

**The rule for all of them: a lost row must never mean something.** A tick without a row is refused, or made again from the log, because there has to be one for each. A result without a row is in doubt. No table may say "nothing was observed" or "the same as before" by leaving a row out.

A row of `knotrail_placed` says from which tick to which the same result holds: the first tick, the tick after the last one or "open", whether it is a value, pending or absent, the number of the result, its provenance if that differs from the cause, whether the occurrence reads an earlier tick, and a digest. The digest covers the cause as well, so a row that points at another whole result is noticed.

The number of a result is never given out twice.

**One limit in bytes counts everything derived:** rows, causes and values. Over it, first values go that hold at no tick any more, then the rows of the oldest ticks, then results that no row points at. There is no "last use", so reading results back leads to no writes. An old tick without rows is computed from the checkpoint before it.

**Where there is no row, the result is in doubt.** That is what makes it lazy and what makes loss harmless:

- An occurrence nobody asked for needs no row, so the first tick of a graph marks nothing.
- When a result changes, the row before is closed at that tick. If the new row is lost, there is a gap and not an old answer.
- A row with a wrong digest counts as no row.

**One loss still shows an old answer:** a page of the file that kept an older content, because the drive reported a write that it did not make. A row can then be back as it was while it was open, whole and with a right digest. A read cannot notice that. The audit can, in one pass over the table and without running anything, because count and combined digest no longer fit.

### A missing result never changes an answer

**A missing result may raise the cost of a run. It never changes an answer.** This is a permanent condition for v0.9. Values, learned graphs, uses, causes, provenances and later predictions are those of a session that never stopped, if both have enough budget.

It has to hold without a limit in bytes, with exactly the room that is needed, with less, with room for one result, with none, if results are left out at random, if the session is opened again after every tick, and if results are dropped, saved and opened again and again. Histories have uses with delays, learning that changes the graph, corrections and replacements of results. A wrong value must not get into a later save either. The tests are in `tests/sessions_missing.rs`. **The condition counts as not met until they pass and somebody else has reviewed them.** Replacing a computation and going on from a checkpoint are to be added to the same histories.

A row alone cannot say it. If the result of an occurrence that reads an earlier tick is lost, the one above it still holds at the last tick and is wrong at the next. So the counts of a session also say whether a result that held has no row, and [the first tick after opening](session-format.md#results-and-where-they-hold) depends on that.

### Made again from the log

**With every derived table deleted, the log, the graphs and the consumer's code give the same session:** the same statuses, values, causes and provenances, and for an evolution the same commit at each tick. This is a condition with a test: delete the tables, open, settle, and compare with the session that was never cut.

It holds for deterministic operations only, which the consumer declares by its version. The test deletes tables at random moments of random histories, not only at the end. If a learned graph comes out with another commit than the log names, that is refused with the entry and both commits. Neither is silently chosen. The learned commits themselves are in the repository, so they can be read even then.

### A missing result and a wrong one

| Case | What happens |
|---|---|
| Missing, dropped or never asked for | It runs again when needed |
| Bytes that do not match the digest of the row or value | As missing, and reported by the audit |
| A whole result in the wrong place | Its cause does not match the row, so as missing |
| A whole row from an earlier time | Believed by a read. The audit notices it by count and combined digest |
| A value that was wrong when it was saved, with a right digest | **No storage can notice this.** Only a cold run can. `Session::check` and the audit compare with one |

A cached value never enters the log by itself. The one place where results gain authority is a checkpoint, and only after it was [verified](#verifying-it).

## A long history

Going on after a restart never replays the log, because the derived tables are saved with it. Replay is needed when they are lost, when an old tick is asked for, or with other code. Three things keep that and the file bounded:

1. **Rows of old ticks go** once the limit in bytes is reached. Those results are then in doubt, which costs time if somebody asks, and no evidence.
2. **Old entries can be sealed.** A run of entries moves from the database into a pack, listed with its length like the others. The chain of digests runs through it, and the last entry always stays in the database.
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
- Its **reach**: for how many ticks back, and for which occurrences, it holds results. That is at least everything that a use with a delay can read **in the commit for the next tick**, which can differ from the one the last tick ran on. The consumer can ask for more.
- Each of those results with status, value, cause and provenance. What is pending is stored as pending, with what it waits for. What is in doubt is settled first.
- The digest of the checkpoint before it, if there is one. Results that are the same as there are not written again, because a reach can be most of a graph.

**What is built differs in three points,** and [its bytes](session-format.md#a-checkpoint) are right about today. Every result is written again. The reach is not written down and cannot be made larger. The base of an evolution is the commit of tick 0 and has no field.

**Whatever changes later computation or learning must be in the graph, in the log or in a result.** That is the consumer's part of the contract, since the engine cannot see what is kept elsewhere. It includes learned relationships and weights, new operations, the conditions under which something applies, statistics that steer later decisions, work that is pending, and the state of a random generator. A cache whose loss changes only the time may stay outside.

One test finds most omissions: end the process, continue in a new one that is given only the repository and the code, and compare with the session that went on.

### Equal today is not enough

**A session that goes on from a checkpoint must behave from then on as the one that never stopped, in its results and in its refusals.** It may refuse where the other one answers for four reasons only, each with an error of its own:

1. The evidence that is needed was cut on purpose.
2. The contract is another one, and the caller has not chosen how to go on, or has chosen to go on from here and the call needs a tick from before the change.
3. Damage was detected in the log, the row of the session, the graphs, or a checkpoint whose entries were cut. Only the call that needs it is refused. A damaged derived row never refuses anything, because it counts as missing.
4. Making lost state again would exceed the limit that the caller set for exactly that.

Any other difference is a fault of the engine, also a refusal that the uninterrupted session does not give. "Never stopped" is meant literally: the other session is not one that was resumed in another way.

**Right after opening, before anything is settled, whatever was settled at the save reads the same.** The only exception is a value that the limit in bytes dropped, and it says so.

**Limits.** Logical work does not depend on what is kept, so a limit on it refuses the same calls. Physical reads, operations that run, their cost and their bytes do depend on it, today as well: a session with an empty cache reaches such a limit earlier. The test compares refusals with limits on logical work and without the others. A trace is compared by its answers and logical counts, not by what ran and what was reused.

**Making state again** is work of its own kind: computing results from the log because their rows were dropped or lost, or lie before a checkpoint. It is counted in full, has a limit of its own, and is never left out of the account, because it is exactly what a budget has to protect against. A call that needs more is refused by that name before it changes anything. The limit is an option of its own beside the budget, counts logical work, and holds for each call. It is never counted as the logical work of the call that needed it. Opening runs no operation. If it has to make the rows of ticks from the log, it counts the entries it reads.

**Reading without computing.** `value`, `cause`, `provenance`, `status` and `revision_at` return nothing today if a result is not known. They will say why: never computed, dropped, or cut. These are cases of the returned value and no errors. "Dropped" and "cut" are no answer, so nobody can take them for one. A call that has to compute is refused instead. Two sessions may differ in what was dropped, and never in a value.

The hard case is a later edit that reads something outside the reach, for example through a longer delay than there was before:

| | Entries before it are there | They were cut |
|---|---|---|
| A read within the reach | From the checkpoint | From the checkpoint |
| A read outside it | Computed from the log | Refused, naming the tick and the cut |
| A change to an earlier tick | Computed from the log. This checkpoint and later ones are void | Refused in the same way |

An empty history is never put in the place of one that was cut. **After a cut, the first tick that can be changed is the one after the checkpoint.** The tick of the checkpoint and its whole reach are fixed, so that no withdrawal can ask for an observation that is gone. An older tick inside the reach can still be read.

An evolution can learn a longer delay after a cut. The edit is accepted, and the first call that has to read behind the cut is refused as cut, which is the first reason above. The way out is to replace or withdraw the result that proposed the edit, whose tick lies after the checkpoint. A rebase is no way out: it starts every tick again, so after a cut it is refused itself. An edit that was proposed at the checkpoint's own tick is covered, because the reach is taken from the commit for the next tick.

This is a permanent condition with a test. Random sessions are continued from a checkpoint and beside it without one, and compared after every call: observations, edits, learned edits, pending results that arrive, corrections on both sides of the checkpoint, refusals, probes and rollback. Checkpoints are set right before and right after an edit that a result proposed. In some runs another process verifies an earlier checkpoint while the session learns, corrects its past or is killed.

### Verifying it

Making a checkpoint settles only what it needs of what is in doubt, and takes the results that hold, so it costs its reach and never a replay. It has the budget of `settle` and can be refused by it. Verifying it is a call of its own, which can run in another process **while the session goes on learning**:

- It computes from the last checkpoint before it that has authority, or from the start, with nothing taken from the cache, and compares every field.
- It reads only what never changes: log entries up to a number, commits by their pins, and the checkpoint by its digest. What the session does meanwhile is not seen.
- It ends in a receipt that names the digest of the checkpoint, the digest of the log up to there, the contract, the range it covered and the verdict. It says nothing about any later state.
- A session has one writer, so the verifier does not write into the log. The session admits the receipt: it compares these digests with its own at once and adds an entry. **The checkpoint has authority once that entry is saved,** so a cut needs a saved one. The same receipt a second time changes nothing. If the process ends before the save, the receipt is offered again.
- A verifier sees a checkpoint only after it was saved. A receipt for one that no log has is refused as unknown. A receipt that started from a checkpoint which does not count any more is refused too, whatever it found, and the checkpoint has to be verified again from one that counts or from the beginning.
- The receipt is compared with the contract of the checkpoint, not with that of the session now.
- **Void is a fact of its own, and final.** A correction of an earlier tick comes after the checkpoint in the log, so the digest up to the checkpoint stays the same and cannot show it. Which checkpoints it makes void follows from its tick by the rule below, so the entry need not name them. They stay void when the correction is taken back, and a receipt for them is refused as void.
- **What makes a checkpoint void:** every accepted entry that touches a tick up to and including its own. That is a late observation, a replacement, a withdrawal, a reinstatement, a revise whose first tick is not after it, and every rebase. It does not matter whether the occurrence is in the reach or whether the value is the same, since the evidence is no longer what was verified. An entry that names another contract does not.
- **A receipt is a claim.** Whoever can write the file can write one. It guards against faults and not against forgery, and names the program and version that made it. If a second receipt disagrees, that is recorded and the checkpoint loses its authority. What needs it is then refused as damage that names both receipts, until the entries are attached and it is verified again.
- If a field differs, the receipt names it, and the checkpoint is never used. The log stands as it is. The finding is reported, because a wrong value was being served, and all derived state of that stretch is dropped.
- Compaction and a cut keep what a running verification needs, or it ends without a verdict and can be tried again. It never ends with a wrong one.

Verifying costs a cold run of the stretch since the checkpoint before. The distance between two checkpoints therefore sets three costs: verifying, the longest replay, and an old tick. I start with 1,000 ticks as the recommendation, and the measurements decide.

Running each operation once on its saved inputs would be cheaper, but a wrong input would pass. So that does not count as verified.

### Dropping and cutting

These have two names, and the audit reports them apart:

| | Drop | Cut |
|---|---|---|
| What goes | Derived state | Evidence before a verified checkpoint |
| Costs | Time, if somebody asks | The session can no longer compute, change or audit those ticks, and cannot run new code over them |
| Happens | At a limit that the consumer sets | Only when called, and only behind a verified checkpoint |
| Leaves | Nothing | An entry with the digest, the number of entries and the ticks that went, and the sealed entries themselves in their packs |

**A cut destroys nothing by itself.** It detaches the sealed entries, and lists their packs as detached. They can be attached again. Before a cut, the checkpoint it relies on is made whole, so that it refers to no earlier one. Deleting these files is a second call that names them. **After that, one verification is all the authority the past has:** a receipt that disagrees later is recorded and every audit names the checkpoint as disputed, but the session goes on from it, because nothing better exists. The call says so, and with how many receipts. So nobody loses the beginning of an experiment by saving space in a session.

## When the consumer's code changes

Opening with another contract than the saved one is refused, and names both. The caller then chooses, by an argument of opening:

| Choice | Meaning |
|---|---|
| Compute again | The new code runs over the whole log. Old results are not used. It becomes a new session under a name that the caller gives, and the old one stays under its own until the caller removes it, so a failure half-way loses neither, nor what the old code had learned. This is what a new `version` does today, but silently |
| Go on from here | Needs, in the last save, a checkpoint at the last tick that was verified with the old code, so **before** the change, and that is admitted and not void. Without one the refusal says that the old program has to make it. Its values stand as the old code made them, and the new code computes what follows. The log says at which entry the contract changed. Ticks before are read only |

"Go on from here" is for a learner whose code is improved while its past stays what it was. There is no third choice that takes over unverified values.

Other numerical rules are another contract and refused in the same way. A new codec has to read what the old one wrote, and then says so by keeping its version. If it cannot, translating the values makes a new session, whose first entry names the digest of the old log.

One version covers all operations. An operation that needs its own already has one: its [method](causes.md) is part of its cause, and the row of the session names all methods together. So a change to one kind can leave the others alone, and the cause needs no further field for it.

## What replacing a computation needs

v0.10 lets a consumer replace part of a graph by another computation, either because it behaves the same or because the consumer's own objective prefers it. The storage has to carry that without another change:

- **From which tick.** The entry "revise" names the first tick it applies to. Zero means every tick, as today. A later one means "from here on": earlier ticks keep the commit they ran on and the answers they gave.
- **Why.** The same entry can name a receipt. The commit, the receipt and the entry are written in one transaction.
- **A preference is no equivalence.** A receipt says which of the two it is. For a preference it holds the name and version of the objective and the scores that the consumer gave. The engine keeps them and never reads them.
- **A private alternative is a fork.** Its first entry names the parent session, the entry it starts from and the digest there. It shares everything before without copying, finds results by their cause, and has its commits on no branch. It is marked as a trial, so it never looks like history. Dropping it is one call, after which only a receipt can remain.
- **What a receipt rests on.** It names lineage, the commits before and after, the region, the three parts of the contract, and the range of entries it saw, by numbers and digest and not as a copy. A later receipt can name one that it continues. Receipts are evidence and are never dropped as derived.
- **What a receipt keeps.** Commits that only a receipt or a kept check names are roots for compaction. A cut that takes away what a receipt rests on says so in its entry, and the receipt can then no longer be requalified on that evidence, visibly and for good.
- **A new kind of operation is not another contract.** If it names its own method, the version of all others stays, and nothing has to be computed again.
- **A replacement with a past of its own.** At ticks before the first one it runs on, it was not in the graph. A read of that is "before the start", as for every occurrence that was added later. A trial has to begin at the same tick, as a fork does. One that ran over the whole history from the start has seen another computation than the one that is published.
- **Going back** is one more revise with its own reason. The computation that was replaced, and its receipt, stay in the history.

## The declared index

After opening, a session has to know who reads an earlier tick, who can be found under a topic and who watches one. Today it asks the consumer about every occurrence. This index keeps the answers for one commit and one version of the operations:

| Map | Key | Value |
|---|---|---|
| `D` | Occurrence | Longest delay, topics, watched topics. Only for those that have any |
| `T` | Topic (four words), had or watched, occurrence | Nothing |

The two are trees of chunks like those of the graph, under a root object that names the state, the version of the operations and the longest delay. Keys may have six words here. An edited graph shares all chunks that did not change, so the index of the next commit costs what was edited. It is a pure function of the two, so an audit can make it again and compare the root.

`Operations::version` therefore has to cover `delay`, `topics` and `watches`. The documents say so for the delay already. Today every opening asks again. With an index that is stale, a change would not be followed where it should be. So **whenever an operation runs, the engine asks the consumer again and compares with the index.** It has the occurrence and its uses at hand then, so this reads nothing more. A difference is refused with its reason: the operations changed and their version did not. `Session::check` covers what does not run.

### The order index

Stopping early has to visit what changed in an order in which inputs come first, without knowing how far the change will reach. An order found within the affected part would need all of that part first, which is what stopping early avoids: one operation instead of a million. So each occurrence needs a height above those of its inputs.

A second index keeps it: occurrence to height, and whether its provenance is needed. It exists only for a session that stops early, and is made once, when that is switched on. An edit changes the heights it has to, as in memory today. That can be many if a long chain gets a new input at its beginning. Heights depend on the order of edits, so the audit checks that each is above those of its inputs, and not that they are equal to a new one. A height that is wrong in the file could end a change too early, so it stands under the root like everything else in a tree.

## What opening does

1. Read `knotrail_meta` and the features. Refuse what is not understood.
2. Open the packs by their headers and compare lengths.
3. Read the session row and its last log entry. Compare the digest and the count.
4. Open the indexes for the commit and the version of the operations, if they are there.

Then it is open. A result, an observation or a chunk is read when somebody asks, and checked then.

| | Today | Proposed |
|---|---|---|
| Open | Every use of the graph, every tick | The rows above, whatever the size |
| First demand for the last tick | All history behind it | Its own rows, if they were saved |
| First tick after opening | What it touches | The same, and the rows it needs |
| Save | New ticks and results, all replacements | New entries, results, rows, closed rows |
| Memory | Something for every occurrence | What was asked for |

Costs that remain:

- **Without an index** for this commit and contract, everything is read once, and the index is saved. The result of opening says which of the two happened.
- **A save writes more bytes for a tick than today,** since it also says where results hold. I expect about 60 bytes for each changed result, and again for the row it closes. An earlier version of this page compared that with 624 bytes for about 25 results. That was wrong: v0.8.0 counts only encoded values there, and leaves out the cause, the identity and the digest, 96 bytes that it stores for each result. Counted alike, I expect about twice as much as today. The measurement decides.
- **Switching on stopping early** reads the whole graph once, to make its index.

## What is checked when

| Damage | Noticed by |
|---|---|
| Another program's file, an unknown format or feature, an unfinished repository | Opening |
| A missing pack, or one of another length | Opening |
| A pack of the same length with other content | The first read of each object. Comparing its directory at opening would read 48 bytes for every object |
| A changed or lost name of a branch, a note or a session, also an older row that was whole | The first question for any of that list, `check_heads`, a backup, and a compaction for branches and sessions |
| Damage in what the repository says about itself, its features or its packs | Opening |
| An empty database, new or found, beside packs whose names begin with its own | Opening and creating. It is refused as lost, unless the caller says that it is meant |
| A session of another lineage, contract or cause version | Opening |
| The end of the log missing | Opening, by count and digest |
| Damage in a chunk, log entry, row or result | The first read of it |
| A missing row of a tick | The first read of that tick |
| A whole row from an earlier time, wrong counts | Audit, in one pass and without running anything |
| Damage in the middle of the log, a wrong index | Audit |
| Rows that contradict the log | Audit with a cold run. If it takes a sample, it says which ticks it left out |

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

The log keeps every replacement and v0.8.0 only those that count, so a history that replaces the same place often takes more space by design. That case is reported beside the limit of 1.25.

Not possible, and said before anything was measured: a complete older copy of a repository put back, or a write-ahead log cut at the end of a transaction, is a whole earlier state. Nothing inside the file can tell. The same holds for a copy made with the file system: it has the `copy` of its original, so the two cannot be told apart. A flipped bit in unused bytes may pass, since it changes no answer.

## Still open

1. The bytes a save may write for each new result. The reviewer and the author proposed different limits. Both are recorded with the conditions.
2. The distance between checkpoints, and the number of segments that are joined. Both are measured, not argued.
3. The byte tables. They follow once the layout is agreed, and then somebody else writes a reader from them.
