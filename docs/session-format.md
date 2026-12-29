# Bytes of a saved session

This describes every byte of a session that is saved in SQLite, so that a reader can be written without looking at the Rust code. [`scripts/check-log.py`](../scripts/check-log.py) is such a reader, and [`scripts/read-log.py`](../scripts/read-log.py) is a second one, written from this page alone by somebody who had seen neither the first nor the code. Its part about checkpoints came later. Its author had seen parts of the first reader, but not the code. What the page left open or had wrong there was then answered from the code and corrected here. **Released with v0.9.0.** v0.10 adds two tables that nobody has to read. What a session is told and what follows from that is in [compute](compute.md#the-log).

A reader that meets something this page does not allow must stop instead of guessing.

## Conventions

- Numbers are unsigned and little endian. `u8` and `u64` are 1 and 8 bytes. In a column of type INTEGER a `u64` stands as the signed number with the same 64 bits.
- A **pin** is 32 bytes, most often a SHA-256 digest.
- A **blob** is a u64 length and then that many bytes. **Text** is a blob of well-formed UTF-8.
- An **optional** something is a u8 that is 0 if there is nothing, or 1 with the thing behind it. Any other number is refused.
- **Digest of** several things means SHA-256 over their bytes, one directly after the other. Names in quotes stand for their ASCII bytes, without a length and without a zero behind them.
- Nothing may follow the content described here.

## Tables

| Table | Columns | Rows |
|---|---|---|
| `knotrail_session` | `id`, `name`, `format`, `digest`, `content` | One for each session. Names are unique |
| `knotrail_log` | `session`, `number`, `digest`, `entry` | One for each entry. `session` is the `id` |
| `knotrail_tick` | `session`, `tick`, `digest`, `content` | One for each tick, without gaps |
| `knotrail_checkpoint` | `session`, `number`, `content` | At most one for each Checkpoint entry. `number` is that of the entry |
| `knotrail_placed` | `session`, `node`, `first`, `until`, `provenance`, `digest`, `result` | One for each occurrence and span of ticks at which one result holds |
| `knotrail_result` | `number`, `cause`, `codec`, `kind`, `identity`, `digest`, `holders`, `value` | One for each result of a codec, whichever sessions use it. `cause` and `codec` together are unique |
| `knotrail_derived` | `session`, `turn`, `rows`, `sum`, `bytes`, `gaps`, `digest` | One for each session, and one with `session` 0 for all results |

Since v0.10 there can be two more, and v0.9.0 leaves both alone. `knotrail_dropped` says for which places without a row a call pays. No answer rests on it. See [What a call is charged after an opening](dropped-ranges.md). [`knotrail_doubt`](#which-results-were-found-to-be-wrong) says which results were found to be wrong, and can be made again from the logs.

**The columns stand in this order, and the one that can be long is the last,** because SQLite walks through all pages of a long value to reach a column behind it, so that digests can be read without the values.

`name` is TEXT. `entry`, `content` and `digest` are BLOB, and a digest has 32 bytes. `provenance`, `cause`, `identity` and `sum` are BLOB with 32 bytes, and `value` is a BLOB. All others are INTEGER. Only `provenance` can be NULL. A database of this library has other tables beside these, which a reader leaves alone.

The log has authority. The rows of the session and its ticks follow from it and from the graphs, except for the branch and the index. The row of a checkpoint may be missing, since a session can always be made again without it. **The last three tables are [derived](#results-and-where-they-hold).** Losing any row of them costs time and nothing else.

These tables stand in the repository of the graphs, whose table of features then has `sessions` with version 1. Whoever does not know them can read the repository and must not write to it, because a compaction has to keep every commit that a session names. The repository also has [a sum over the list of sessions](ordered2-format.md#the-seal), so a lost one is never taken for one that was not there. A database that is no repository has no such sum. The log names all of them for a session. For an evolution those that its ticks ran on are only in `knotrail_tick`, so **a compaction has to refuse unless all these rows are whole and add up to the sum in the row of the session.**

## The log

Entries are numbered from zero without gaps, and are never changed. An entry is:

| Bytes | Content |
|---|---|
| 8 | Its number |
| 1 | Its kind |
| 32 | The commit for the next tick after this call |
| 1, or 1 and 40 | The logical limit of the call, optional: five u64 for operations, reads, cost, bytes and edits, in this order. In each of them the largest u64 means no limit. If nothing is limited, the whole is left out, so five such numbers are refused |
| The rest | What was told, by kind |

Its digest is that of `"knotrail.log.4"`, the digest of the entry before it and the entry. Before the first entry stand 32 zero bytes.

| Kind | Entry | Content |
|---|---|---|
| 1 | Begin | Pin of the lineage, a u8 that is 0 for the log of a session and 1 for that of an evolution, text with the name of the session, a [contract](#a-contract). The commit of the entry is where the session began |
| 2 | Observe | u64 tick, u64 number of values, and for each the u64 occurrence and a blob |
| 3 | Observe late | u64 tick, u64 occurrence, a blob. Nothing writes this yet |
| 4 | Replace | u64 tick, u64 occurrence, an optional blob. Without one the result is restored |
| 5 | Withdraw | u64 tick, u64 occurrence |
| 6 | Reinstate | u64 tick, u64 occurrence |
| 7 | Revise | u64 first tick that runs on the commit of the entry, an optional pin. Zero means every tick, and the number of ticks only those to come |
| 8 | Rebase | Pin of the commit that an evolution starts from now. The commit of the entry is what it learned from there |
| 9 | Contract | The contract that holds from here on. Nothing writes this yet |
| 10 | Checkpoint | Pin of a [checkpoint](#a-checkpoint), u64 number of ticks. The checkpoint stands on the entry directly before this one |
| 11 | Verified | u64 number of the entry of a checkpoint, the pin of that checkpoint, u64 number of the entry it was made again from, u8 finding, what the finding says, an optional pin with the name of all methods that it was made again under, text with who compared. The finding is 0 if both agree, and says nothing more. It is 1 if a tick ran on another commit, and says u64 tick, the pin in the checkpoint and the pin that came out. The tick can be the one to come. It is 2 if a result is another one, is missing or should not be there, and says u64 tick and u64 occurrence |
| 12 | Cut | Reserved. Its content is not defined, so a reader refuses it by name |

- The first entry is a Begin, and no other is.
- The ticks of Observe count from zero without gaps. Its occurrences are in strictly ascending order.
- Every other tick is one that an entry before has observed. The first tick of a Revise can also be the number of ticks so far.
- The blobs are what the consumer's codec wrote. This page says nothing about them.
- The pin of a Revise is something that the consumer keeps, for example a receipt. It is stored and never followed.
- A Checkpoint and a Verified change no commit, so they name that of the entry before, also in the log of an evolution and also with a finding.
- A Verified was made again from entry 0, the beginning, or from an earlier Checkpoint than the one it names. That one is not void, and a Verified before found it equal.
- Any other kind is refused by its number.

**The logical limit** is `Budget::logical` as it was when the call was accepted, and that of the first entry the one that the session began under. It is there so that a later correction does not buy more work for an old call than its caller allowed. **For now it is only stored and read back.** Making a session again from its log does not hold any call to it. That is a later step. Physical limits are not recorded, because what they refuse depends on what is cached. Neither is `Options::operations`.

For now each accepted call is one entry. **Nothing may rely on that.** A later version can write one entry for several revisions of a session that were published as one. It has to give that entry a kind of its own, the row of the session another `format` or the repository a feature with the need `read`, so that whoever does not know it refuses it by name.

Calls that were refused, probes, and calls that only compute leave no entry.

An entry names only commits that are in the repository. A session that followed one which is not there cannot be saved until it is.

### A contract

A blob, and in it a blob with `"knotrail.contract.1"`, the pin of the operations, the pin of the codec and the optional pin of the numerical rules. These are `Operations::version`, `Codec::version` and `Operations::numerics`. A reader refuses any other text at the front as another format.

**A reader compares every contract in the log with its own before it decodes any value,** also one that a later entry names, and refuses another one by the part that differs. The bytes of 5 as a little-endian number are 360287970189639680 to a big-endian codec, and nothing in the bytes shows it. The versions are the only protection: a codec that reads the same bytes as other values and keeps its version is not noticed.

### A checkpoint

What the session was after so many ticks. Its digest is that of `"knotrail.checkpoint.4"` and the content, and stands in the entry that names it.

| Content | Must be |
|---|---|
| u64 number, Pin | The entry directly before the one that names this checkpoint, and its digest |
| Optional pin | The digest of an earlier checkpoint that this one builds on, or nothing if it has the commits of all ticks. The earlier one [counts](#a-checkpoint) when this one is made |
| u64 version of the rules for causes | 2 |
| Contract | The one that holds at the entry |
| Optional pin | The name of all methods that the results were made under, from `Methods::name` |
| u64 number of ticks | That of the entry, at least 1 |
| u64 number of runs, and for each a u64 tick and a pin | The commit from this tick on, until the next one. In ascending order of ticks. The first is the number of ticks of the checkpoint named above, or 0 without one. The last holds for the tick to come and is the commit of the entry. Two runs in a row never name one commit |
| u64 number of results, and for each: | In ascending order of tick and then of occurrence |
| u64 tick, u64 occurrence, pin | Where it stands and its cause |
| Optional pin | Its provenance, if that is not its cause |
| u8 | 1 for a value or 0 for one that waits |
| With 1: pin, blob | The identity of the value, and the value as the codec wrote it |
| With 0: u64 count, and for each wait: | At least one, in the order in which the operation names them. u8 0 for an observation. 1 for the result behind a use, with the u64 id of the use. 2 for a declaration. 3 for a topic, with its pin |

The results are all of the last tick, and of the ticks before it those that a use with a delay can still read from the tick to come on, by the uses in the commit for that tick. The longest delay in the row of the session does not bound them, since that commit may never have run. An occurrence that the graph of a tick does not have has no result there, also if something was observed for it: learning again can take it away. So a reader without the graphs cannot tell whether a result is left out.

- **Any checkpoint may have all commits.** A session builds on the last one that counts and that it knows to be there, and on none if there is no such one or if the caller wants a whole one. So one that nobody verified, or that was never kept, does not make those after it useless.
- **Nobody uses a checkpoint under other methods than those it names,** also if only one side has a name. Who goes on starts from an earlier one or from the beginning, and a new one builds only on one with the same name. Who verifies one under another name refuses that and writes no receipt, because a difference would say nothing about the checkpoint. So the name in a Verified is the one in the checkpoint that it is about. The entry does not say it, so without the checkpoint a reader cannot compare them. That a checkpoint names other methods than the row of the session is no damage.
- **Everything is written out,** also results that the checkpoint before has. It does not say how far back it reaches. An evolution started from the commit of tick 0.
- A result that was replaced is a value with the bytes of the Replace entry, and has no provenance of its own.
- Two results with the same cause are the same: both wait for the same, or both have the same identity and the same bytes. Only their provenance can differ.
- If no entry between two checkpoints touched a tick or one before it, both say the same of the results of that tick.

**Whether a checkpoint counts** is not in it but follows from the entries behind it:

- It is **void** for good as soon as a tick before its number of ticks is corrected or revised, or the evolution is rebased. A Revise from its number of ticks on leaves it as it is.
- A Verified entry names a checkpoint that is not void at that point. Its finding says whether the log led to the same.
- It counts if it is not void, was found equal at least once and never found different. A session may go on from it only if it and each one that it builds on, directly or not, counts and is there. No checkpoint takes the place of the entries before it.
- A Verified speaks for the results and the commits that are in the checkpoint, and not for those of the one it builds on. That one can be lost, and this one is verified all the same.
- Of several entries that found it equal, the one that was made again from the earliest entry counts. If the checkpoint that this one started from is found different later, the other no longer counts as found equal, until it is verified again. The same then holds for those that started from it, and each of them has to be verified again by itself.
- A Verified entry starts from the first entry, or from an earlier checkpoint that counts at that point. If its start stopped to count while somebody still verified from it, the receipt says nothing, whatever it found. A session does not take it, so there is no entry, and a log that has one is damaged.
- **A receipt is trusted.** Whoever can write the file can write one. It guards against faults and not against forgery. The number of the entry it was made again from is taken on its word: a false one lets the checkpoint keep its authority when the real start is found different, or lose it with one that it never rested on. A reader can only check that this entry could have been the start. A receipt on its way from one process to another has no digest until it is an entry, so whoever carries it has to protect it.

Three things that a reader may ask:

- **Is a log damaged in which a checkpoint builds on one that a receipt had found different before?** Yes, as with any that did not count when the later one was made. Only the content of the later one shows it, so without its row there is nothing to refuse. The engine does not look for it. It goes on from the later one only if the earlier one counts.
- **May a receipt name another commit at a tick that is only in the checkpoint that this one builds on?** It is no damage, and it takes the authority away like any other difference. But the engine never writes one, because it compares only the commits from this checkpoint's first run on. This checkpoint has no commit there to compare the receipt with.
- **Can a reader check that a checkpoint builds on the last one that counts?** No, not from the log. A session builds on the last one that counts and that it knows to be there, and the log does not say which were lost. A reader can check that the earlier one counted at that point, and no more.

**What says that a checkpoint can be used,** and what each of these rests on:

| Mark | How it is known to be right |
|---|---|
| Digest of the content | Checked by itself: the entry names it |
| The entry it stands on, its contract, its number of ticks, the commit for the tick to come | Checked by themselves against the log, when it is put with the log |
| The methods it names | Compared with those of whoever wants to use it. That a name stands for what the consumer does is trusted, as with the version |
| What it builds on, and where its commits begin | Checked against the log in the same way: an earlier entry names that digest and that many ticks. A lost one gives doubt, and the session starts further back |
| Its other commits and its results | Made again from the log by whoever verifies it. Before that they are in doubt, and nobody goes on from them |
| The identity of each value | Checked by itself: the value is decoded and named again. If that fails the session is refused, because then the codec is another one than its version says |
| Void, found equal, found different, and from where | Never stored. Made again from all entries each time the log is read |
| The row of the checkpoint | If it is missing or damaged, the checkpoint is in doubt and passed over |
| Which checkpoints a running session knows to be there | Not checked while it runs. One that is lost then makes the next ones useless, which costs time, until a whole one is made. Whoever reads the file sees it: a checkpoint that counts has no whole row |
| The commits in the rows of ticks | Checked only all together, by the sum in the row of the session. If one row is missing, damaged or from an earlier save, none is used |

## The row of a session

`format` is 4. A reader refuses any other number before it reads the rest. The digest is that of `"knotrail.session.4"`, then the name as a text, so with its length, and then the content as it is, without a length.

| Content | Must be |
|---|---|
| u64 version of the rules for [causes](causes.md) | 2 |
| Contract | The one that the log names last |
| Optional pin | The name of all methods that the results were made under, from `Methods::name`. Under another one, or if only one side has one, a reader uses no row of `knotrail_placed`, and derives the graphs of an evolution again |
| u64 number of entries | That of the log, at least 1 |
| Pin | The digest of the last entry |
| u64 number of ticks | The number of Observe entries |
| u64 longest delay | At least the longest delay of any use at any tick. A reader without the graphs cannot check it and skips it |
| Optional text | The branch that the session follows |
| Pin | The commit of the last entry |
| u64 | How many Verified entries of the log have a finding other than 0. See [refuted results](#when-a-result-was-found-wrong) |
| Optional pin | An [index](ordered2-format.md#indexes) to open with. It can be lost, or describe another commit, and is not used then |
| 4 u64 | Sum of the digests of all rows of ticks. Each digest counts as four u64, and each of the four is added up by itself and wraps around |

## The row of a tick

| Content | Must be |
|---|---|
| Pin | The commit that the tick ran on |
| u64 | The number of the Observe entry of this tick |
| u64 | The number of corrections that count, and then for each: |
| u64, u8, u64 | The occurrence, 0 for a replacement or 1 for a withdrawal, and the number of the entry that made it |

The digest is that of `"knotrail.tick.4"`, the digest of the first entry of the log, the u64 tick and the content.

Corrections are in strictly ascending order of occurrence and then of the u8. For each place the last Replace counts if it has a value, and the last Withdraw if no Reinstate came later. A result with a replacement can be withdrawn too.

For a session the commit of a tick follows from the log. It is the commit of the entry **before** the Observe of that tick, because an entry names the commit for the next tick. A later Revise that reaches the tick puts its own commit in place of that. For an evolution it follows from the operations. A reader without them can still check most of them:

- The tick to come has the commit of the last entry, and tick 0 the one the evolution began with, or that of its last Rebase.
- A tick has the commit of the entry before its Observe, as in a session, unless a later entry corrected a tick before it or was a Rebase.
- After such an entry, the runs of a checkpoint that was made later give it, if no further one follows. This holds also for a void checkpoint, but not for one that was found different.

What then remains follows from the operations alone.

**Begin says which of the two it is,** and any other number there is refused. Only an evolution learns. So in the log of a session every entry apart from a Revise names the commit of the entry before it, and there is no Rebase. In that of an evolution there is no Revise.

## Results and where they hold

A row of `knotrail_placed` says that one result holds for the occurrence `node` from the tick `first` up to and without `until`. The largest signed number as `until` means that it also holds at the ticks to come, until something puts it in doubt. Spans of one occurrence do not overlap. **Where no row says anything, the result is in doubt.** It is looked for by its cause, and computed if it is not there.

`result` is the `number` of a row in `knotrail_result`. `provenance` is NULL if it is the same as the cause. The digest is that of `"knotrail.placed.4"`, the digest of the first entry of the log, the u64 occurrence, `first` and `until` as 8 bytes each, the cause of the result and the provenance. So neither a row of another session nor one that names another result passes.

A result has `kind` 0 if it is a value: `value` is what the codec wrote, and `identity` what `Operations::identity` gives for it. Its `kind` is 1 if the operation waits. `identity` is zero then, and `value` holds what it waits for, one after the other: a u8 0 for an observation, 1 and a u64 for a use, 2 for a declaration, 3 and a pin for a topic. The digest is that of `"knotrail.result.4"`, the pin of the codec, the cause, `kind` as 8 bytes, the identity and the value. `codec` is the first eight bytes of the pin of the codec as a signed number, little endian. The cause does not depend on how a value is written, so sessions with two codecs have a result each. `holders` is how many rows of `knotrail_placed` name it.

A row whose digest does not match says nothing, and neither does one that names a result that is gone. The next save writes all rows of that session anew.

**What a save does to them.** In the transaction that adds the entries of the log, every row that speaks for a place that changed is ended or dropped. Only then are new ones added, as far as there is room. A program that adds entries and knows nothing of results has to do the first part too, or drop all rows of the session.

**A save knows which rows it has to find.** SQLite says nothing if rows are out of order in their tree or missing in an index: it finds fewer of them. So whoever ends rows of an occurrence compares what the search by occurrence finds with what the index by `until` says, or with all rows of the session, read in order and compared with their count. Each statement has to change as many rows as it should. If something does not fit, or SQLite calls one of these three tables malformed, nothing is written, and the save begins once more in a new transaction. That one reads everything again, since somebody else can have written meanwhile. It asks SQLite's `integrity_check` for the whole file, drops all rows of the three tables if these are still damaged and nothing else is, and writes the rows of this session anew. Before the commit the same check has to find nothing. The other sessions find no count then, and do the same when they are saved next.

`knotrail_derived` counts: `rows`, their `bytes` and in `sum` their digests added up as for the ticks, four u64 one after the other. A row of `knotrail_placed` counts as 72 bytes, or 104 with a provenance, and a result as 121 bytes and its value. `turn` is another number after each save of the session that wrote results. v0.9.0 adds one, and since v0.10 it is taken at random from 1 to 2^62, because two copies of a file that count on from the same number can meet. **In the row with `session` 0 it is 0 until all results are dropped,** because nothing established them, because their tables were damaged, because one was found to be wrong or because somebody asked for it. Since v0.10.2 it is another such random number from then on, after each time. So a program that still holds some of them can tell that they are gone. An earlier version sets it back to 0 when it drops them, and then a program that took some while it was 0 does not notice. **If there is a refutation and it is 0, nobody may use the shared results or add to them,** since such a version can have shared those of an evolution in doubt. They can stay until all are dropped, and then the number is another one. The rows of `knotrail_placed` that name them stay too, but whoever saves a session ends its own from the first tick on that a new entry can reach. Whoever finds another number than after his own last save writes all rows anew. The digest is that of `"knotrail.derived.4"`, `session` as 8 bytes, the digest of the last entry of the log of that session, or 32 zero bytes for the row of the results, and `turn`, `rows`, `sum`, `bytes` and `gaps`, each number as 8 bytes. All `bytes` together stay below the limit that the consumer sets. The results that no row names go first, then the rows whose span ends earliest.

**`gaps` says whether something that held has no row.** It is zero only if every result that held when the session was saved still has its row, and the session that saved it had lost none. Then a place without a row was in doubt when the session was saved. Each row that is dropped for room adds one, in the row of the session it belonged to. Since v0.10 the bit 2^32 says that only a list in `knotrail_dropped` can tell what was in doubt. If there is none, all of it is charged. The rest of the number means what it did. While there is a refutation, the [row of that session](#which-results-were-found-to-be-wrong) names the digest from before. Whoever drops the row has to write the new one there, but only if the old one was right, together with all else that the row names and the shared results. Otherwise it stays as it is.

**Whoever opens a session must not use any of its rows unless all of them together are what `knotrail_derived` says of them,** in number, bytes and sum, they come in the order of `node` and `first` without overlapping, and that row is there with a right digest. A row can be whole and still be wrong: an older one can speak for a tick at which it was closed since. Without the rows every result is in doubt, and can still be found by its cause. That is always right, because a cause names all that a result follows from.

**If `gaps` is not zero, if the rows are not used, or if a single row or its result is missing or damaged, every place without a whole row is lost.** That is more than being in doubt. A result that holds at the last tick can rest on one that is lost, and an occurrence that reads an earlier tick has a new result at each tick. So at the next tick everything above such an occurrence is in doubt, also if that occurrence itself is lost. A program that ends or drops rows without adding all new ones has to raise `gaps`.

### When a result was found wrong

A Verified entry with a finding other than 0 says that the log leads to something else than a session once had. The receipt names the first difference only, others can rest on it, and other sessions share results by their cause. So **the transaction that adds such an entry drops all rows of `knotrail_placed` and `knotrail_result`**, of every session, and leaves a new row of `knotrail_derived` for each with a `turn` that no save had and `gaps` 1, with the bit 2^32 since v0.10. There is no moment at which the entry is there and the results are too. Dropping them goes the way of every [repair](#what-says-that-something-can-be-used): SQLite checks the whole file before and after, and in a file with other damage the save is refused and the entry is not there either.

A session that was open then can still hold such a result. The sum of the numbers of refuted checkpoints in the rows of all sessions tells it: **whoever finds another sum than when it was opened or last saved writes no result,** gives up all that it holds and computes it again. If the row of a session is damaged the sum is not known, and nobody who counted before writes a result. Since v0.10 the comparison is that of the next section, which also tells which entries they are.

### Which results were found to be wrong

`knotrail_doubt` has the columns `owner`, `content` and `digest`, all BLOB. The digest is that of `"knotrail.doubt.3"`, the length of `owner` as u64, `owner` and `content`. **The refutations** are one pin: the digest of `"knotrail.refuted.3"` and a **mark** for each log that has one: the digest of its first entry, how many of its Verified entries found a difference as u64, the number of the last of these as u64, and its digest. Marks stand in ascending order of the first pin and then of the last. If no session has one, they are 32 zero bytes.

| Owner | Content |
|---|---|
| Empty, for the repository | The sum over the list of sessions. An optional pin, the digest of the row with `session` 0 in `knotrail_derived`. Then the marks, as above |
| The digest of the first entry of a session | A u64 and a pin, the entry with which it had given up or learned again everything. A u64 and a pin, the last entry of its log then. The refutations then. An optional pin, the digest of its row in `knotrail_derived`. An optional pin, the commit that it followed before it learned again. **In place of all this** there can be only a u64 with the largest number, and then nothing vouches for the session. Behind either can stand an [origin](#where-a-corrected-evolution-comes-from), and nothing else |

**A row counts only if all that it names is so now,** apart from an origin, which holds by itself. Otherwise it says nothing, which costs computing or learning again and never gives trust. If the sum of the first row differs, each session whose row counts a refutation is asked again: if a mark has as many and the log has its digest at its number, it holds, and otherwise the last such entry of the log takes its place. A mark that names no entry of the log, for example because the log is from an older copy, stays beside it. If a row that is needed for that is damaged, the refutations are not known, and that never means that there are none. Shared results count only if the first row names the refutations of now and the row that `knotrail_derived` has now.

### Where a corrected evolution comes from

An evolution that [began from the evidence of another one](doubted-learning.md#learning-again) has an **origin** in its row of `knotrail_doubt`, behind the rest: a blob, and the digest of `"knotrail.origin.1"`, `owner` and that blob with its length. In the blob stand:

| Content | Is |
|---|---|
| Pin | The digest of the first entry of the evolution whose evidence it began from |
| u64, pin | The number and digest of the last entry that this one had then |
| For each that was left out: u64, u64, u8, u8 | The tick, the occurrence, 0 for an observation or 1 for a replacement, and the reason, which is 0 if the graph of that tick has no such occurrence. Up to the end of the blob |

It has a digest of its own. So it holds also if the `digest` of the row does not match or the refutations are others by now, and whoever writes the row again carries it on. It says nothing about trust, and a row that has nothing else is written also where nothing is refuted. If a reader cannot tell what the row says, that never means that nothing was left out.

The first save also makes a branch at the commit where the corrected one began. Its name is `knotrail/corrected/`, the digest of the first entry of the other one, `/` and that of its own, both in hexadecimal.

## What says that something can be used

**No missing, damaged or inconsistent derived state may change a result without a refusal, and that includes what tells whether it is valid.** **A result is used at a place only if that place is not in doubt.** At opening every place is, and only these take that away, in this order: the row of the place and its result, a checkpoint that counts with all it builds on, a result found by its cause, computing it. Each later one is asked only about what is still in doubt. **For the method of an operation** the row rests on the name in the row of the session, a checkpoint on the name in itself, and a cause names the method of its operation. Computing runs the one of today. [What a checkpoint rests on](#a-checkpoint) is above. Everything that says that something is complete, current or absent is one of three. It can be **checked** by itself, it can be **made again** from what has authority, or it is **doubted**, which means that whoever cannot establish it takes the more expensive way.

| What | Says that | Which | If it is wrong |
|---|---|---|---|
| No row in `knotrail_placed` | A result is not known to hold | Doubted | It is looked for by its cause or computed |
| `first`, `until` and `result` of a row | A result holds at these ticks | Checked by the digest of the row, and against older rows by `sum` | One damaged row says nothing. If the sum differs, no row does |
| `rows`, `bytes`, `sum` | These are all rows, and no older ones | Checked against the rows, and by the digest of their row | No row is used |
| `gaps` | What has no row was in doubt, and not lost | Checked by the digest, which covers the last entry of the log. Else doubted | No row is used |
| `turn` | Nobody else saved results since | Checked by the same digest. Else doubted | The next save writes all rows anew |
| No row in `knotrail_derived` | Nothing | Doubted | No row is used |
| The order of rows in a tree, and an index | That a search finds what is there | Checked by what a save has to find, and at opening by order, count and sum. All of it only by the audit | A row that is missed is doubted. If it is in the way of a save, the last three tables are dropped |
| The row of the results there | How much room they take | Made again by counting them | A save counts again. No answer rests on it |
| `cause`, `codec` and `digest` of a result | This is the result of that cause | Checked by the digest, with the whole pin of the codec. The value is named again and compared with `identity` | It is damaged, and as good as missing |
| `holders` | Who needs a result | Made again by counting. Only what goes first when room is short rests on it | A result goes too early, or too late |
| The rows of ticks | On which commit a tick ran, and what counts there | Checked by digest, by the sum in the row of the session and by their number. Made again from the log | They are written anew, those of others in order beside them. An evolution learns again, and until then a compaction is refused |
| The row of a session | Where the log ends, and that sum | Checked by its digest and against the log | The session is refused by name |
| The number of refuted checkpoints in it | Results from before are not shared | Checked by the digest of the row and against the log | The audit refuses the session. A result that nobody trusts any more could come back only if the number were too low |
| The name of the methods in it | Which methods made all these results, and the graphs of an evolution | Checked by the digest of the row, compared at opening. That it names what the consumer does is trusted | No row is used. An evolution whose ticks then ran on other commits is refused |
| `delay` in it | How far back a use reaches | Nobody relies on it | Nothing |
| `index` in it | Who reads what in that graph | Checked: it is found by its pin and names the graph and the version of the operations | The graph is read instead |

A log that ends too early together with an older row of its session is an older file, and nothing in it says otherwise.

**The repair** for derived data that the audit refuses is `Sessions::forget_results`. It drops the last three tables, and the next save of each session writes again what it knows. Until then the audit still finds no count. Opening and saving a session repairs its own rows as well, and a save that meets damage in these tables does by itself what this call does. It is for damage. For results that are whole and wrong it is [one step of several](compute.md#if-you-do-not-trust-the-saved-results).

**Damage that no save meets can stay in the file.** An index that does not find a result is one case: the result is computed and stored again, within the limit in bytes. This costs time and changes no answer, neither after further saves nor in a backup. Only the audit names it, and `Sessions::forget_results` removes it.

**Dropping rows must never make a file worse.** SQLite gives back every page that a tree names, also one that belongs to another tree, and reports no error. So from the moment that a save notices damage in what is derived, and always in `forget_results`, SQLite first checks all pages, the list of free ones and every tree. Before that nothing more is dropped or written over, and nothing is committed before the same check finds nothing. Rows are repaired only if every message is about the order, the entries of an index or the contents within the last three tables or the rows of ticks. Results are dropped, and rows of ticks are put in order and made again from the log. A page that is named twice, one that nobody names, damage in any other table and any message that is not known are refused as `Failed::File`, with the first message of SQLite, and nothing is written.

SQLite does not know which rows a list has to hold. So in a repository both checks also compare the branches, notes and sessions with [the seal](ordered2-format.md#the-seal), and the second one the format, features, packs and those sums with what the first one saw. A difference is refused as `Failure::Damaged`, and nothing is written.

**A session that is there is never reported as missing.** Whoever asks for one reads the list of all of them in order and compares it with the seal, and does not search in the index of names. If that index lacks a name, the session opens. If the list lacks it, that is `Failure::Damaged`.

**After this refusal nothing at all may be written to the file, compactions included, by any process.** The open `Repository` remembers it in memory. From then on it refuses every write by the same name: saves, `forget_results`, publications, notes, branches and `compact`, as `Failed::File` or `Failure::File`. Reading and the audit go on. So does `backup`, as long as the damage is in what can be computed again. Otherwise it is refused, since SQLite can leave rows out of a copy and not say so. Nothing is marked in the file. So another process, or a repository that is opened anew, finds out for itself when it meets the damage, and until then its writes can make the file worse. A compaction always finds out: it checks the whole database in the transaction that drops the rest, refuses any damage as `Failure::File` and repairs nothing. If only results or rows of ticks are damaged, the `Repository` stays open for writes, and `forget_results` makes the compaction possible again. `tables::save` works in a transaction of the caller, who has to keep to this himself.

Rows that end and results that no longer fit are dropped by healthy saves without this check, because it reads the whole file.

**A save reads again what it wrote and what it could have harmed.** SQLite says that a row was written also if no search comes past it, and a damaged file can make it write over an entry from an earlier save. So before the commit, and after all else is written, a save reads as whoever opens the session does. The first save of a session through a `Repository` reads the whole log in order, follows the digests from the first entry to the last, searches for the first one and each new one, and reads the whole list of sessions. If an entry is missing, out of order or another one, new or old, the save is refused as `Unread::Damaged` and writes nothing, and the session in memory goes on. It does not hold the entries that were saved before, so it cannot be saved whole in another repository.

A save that goes on from one through the same `Repository` reads three things in place of that, and only the three together replace it:

- **The end of the log:** the last entry of the save before, with its digest, each new one, and that nothing stands behind the last.
- **What stood on the pages that it writes.** The transaction is written into SQLite's write-ahead log before the commit, and the numbers of its pages are read from there. The `Repository` remembers which entries and which rows of the list stood on each. All of them have to be found again and be what they were, those of other sessions included. It also remembers for every page of the file, whatever table it is in, which page names it.
- **A stretch of the log,** at least 64 KB and four times the bytes of the new entries. The next save reads on from there, and at the end it begins again at the first entry. This position is in memory only and is never saved.

**What is noticed when:**

| Damage | Noticed |
|---|---|
| A new entry that is not found, or a row behind the last one | At this save |
| An old entry of any log, or a row of the list, that this save writes over | At this save, before the commit. Not at the first save after opening, for an entry of another session |
| An old entry of this log that anything else has damaged | Within one round, before the log has grown by a third |
| A page of any table that the list of free pages names although it is in use | When a save or a publish writes over it, before the commit. Not before the `Repository` knows the pages, see below |
| The row of another session that anything else has damaged | At the next save that reads everything, at opening any session, and by the audit |
| An entry of another session that anything else has damaged | When that session is saved or opened, and by the audit |

Version 0.9.0 read everything at each save, so it noticed the third and the fourth at the next save. **So a save can now go on for a while in a file with a lost or changed row that 0.9.0 would have refused at once.** In a file of 94 MB it was noticed up to 320 saves later. Nothing more was lost in these trials, but in 4 of them a small file could not be opened afterwards, although every entry was still there. **So run `knotrail audit` or `Repository::check_sessions` from time to time, keep a backup, and run the audit before a backup replaces an older one.**

**In a sound file every page in use is named by exactly one other.** If a save or a publish makes a second one name it, or writes a page as something else than it was, SQLite checks the whole file before the commit. **Only that check refuses.** So if the `Repository` is wrong about a page, a sound file loses time and no write. **All of this needs the `Repository` to know the pages of the file.** Then it also protects branches, notes, segments and their parts. Version 0.9.0 had nothing like it for a publish. In 600 rounds of saves, evolutions, publishes, compactions and dropped results on a sound file, none of the 1,200 looks asked for the check.

**Neither version notices everything.** After opening, and after another process wrote, the `Repository` does not know the pages at first. Until it does, a save reads its whole log and protects as well as version 0.9.0, and no better. In 240 trials with a damaged list of free pages and many saved results, 22 lost something in this time, and 26 with version 0.9.0. [How long that is](#when-the-pages-are-known) depends on the log and the size of the file. If the list of free pages then names a page in use, a publish can write over it, and so can a save if it belongs to another session or to another table. Such a row is lost, in version 0.9.0 too, and the audit finds it. **A save that makes a table has SQLite check the whole file before it commits,** and so does a publish. The first save of version 0.10 to a file of version 0.9.0 makes two tables on pages that version 0.9.0 would not take. Each table is made once in a file. The first save to a file of 1 GB took 0.7 seconds on a quiet Mac that had the file in memory, and up to 9 seconds on a machine under load. With small results it takes longer for each byte: 0.8 to 1 second for 170 MB. From a disk it takes at least as long as reading the whole file, which was not measured. **No other process can write to the file in that time.** This is [physical damage that nobody noticed](ordered2.md#what-is-guaranteed-about-damage), which is outside the guarantee.

**Whatever is not certain costs the whole read,** which is what version 0.9.0 did each time: the list of sessions, the counts of all of them with the end of each log, and the log of this session. **If a save has written over something that another session saved, it reads the log of every session, and SQLite checks the whole file.** It is refused if one log is not whole, or if the file is damaged beyond the saved results. Version 0.9.0 did not notice that. A save reads everything

- if it is the first one of this session through this `Repository`, or the one before was not saved through it,
- if another process or connection wrote since,
- if it writes a page of a log or of the list on which nobody has looked yet, which happens a few times after opening,
- if `Sessions::forget_results` or `Sessions::save_index` wrote through this `Repository` since,
- if pages can have moved or cannot be told: after a compaction, a repair, a `VACUUM` or a change of the tables, if the list of sessions gets a page more, and if the write-ahead log cannot be read,
- in a database in memory, in one with `auto_vacuum`, and in `tables::save`, which cannot see what else the transaction of the caller writes.

### When the pages are known

Which page names which is asked of SQLite once, which reads all pages of the file. Packs are files of their own and are not read. This is tried only for as many pages as the whole reads before it have cost, and for 32 more. So in a large file it takes some saves: with 10,000 entries and 64 MB of saved results 57, with 1,000 entries 559, and with 10,000 entries and 1 MB of results one. Where the log is short, reading all of it costs little. In a file whose pages keep some bytes for something else, as the `sqlite3` program of macOS can make with `VACUUM INTO`, the pages are never known. Each save reads everything, and the protection stays that of version 0.9.0 for good. **With two processes that save in turn, each save reads everything, as in version 0.9.0,** and the pages are never known for long. The `Repository` keeps 16 bytes for each page, about 4 MB for a gigabyte of the database without its packs. It is never saved, and the file has no sign of it.

**A whole read takes longer the longer the log is.** A save of one more tick that reads everything, in ms, least and median of 21, and in million instructions. Built for tests and measured once with [`tests/saving_cost.rs`](../tests/saving_cost.rs) on a busy Mac with 16 cores, whose load went from 36 at the start to 10 at the end. So the times are rough:

| Entries | 82 bytes each | 4,170 bytes each |
|---:|---:|---:|
| 1,000 | 0.48, 0.57 (3.6) | 3.68, 4.22 (22) |
| 10,000 | 3.57, 5.60 (28) | 33.97, 38.18 (197) |
| 100,000 | 34.29, 44.24 (277) | 290.92, 297.06 (1,866) |

**A long run saves every so many ticks.** A stop then loses the ticks since the last save.

**The rows of ticks are made from the log and can be made again.** A save that meets a lost one makes all of them again. It does not look for one that it does not need, so such a row can stay lost. That costs nothing under the methods that the session was saved with. **An evolution opened under other methods is refused then,** as `Failed::Tick` or `Failed::Ticks`, because only these rows say what its ticks ran on. Opening it under its own methods and saving it makes them again. If nobody has these methods any more, it stays refused.

**What a save does not notice in the log:**

- **Damage that comes after the save.**
- **Damage below pages that SQLite has in memory.** A connection does not read a page again that it read before and that no other connection changed through SQLite. If the file is damaged below it, a save by this connection can succeed although whoever reads the file is refused.

**One kind of damage is not always noticed by a save.** If a tree of results names a page of another tree of the same kind, for example of the log, and nothing contradicts itself, a save can put its rows into that page. Then other sessions can be lost, unless the save goes on from another one and it is known what stood there. Only a check of the whole file shows this. `knotrail audit`, `Repository::check_file`, a compaction and the repair make one.

**Damage elsewhere never drops a result.** A full disk, and damage in the log, in the ticks or in the list of sessions, are refused by what they are or repaired in their own table. If the end of a log is not the one that the row of its session names, the rows of that session stay and nobody relies on them.

### What a cause has in it, and who notices a change

A row that is taken over is not compared with a cause made anew. This is what stands in for that, for each part of [a cause](causes.md):

| Part of the cause | A change between saving and opening |
|---|---|
| Version of the operations, numerical rules | Refused by name: the contract in the row of the session and in the log |
| Version of the codec | The same. It is not in a cause, but in the digest of each result |
| Rules for causes | The version in the row of the session. No row is used |
| Method of an operation | The name of all methods in the row of the session. No row is used |
| Occurrence, its declaration, its uses, their order and weights | The commit of each tick. For a session the log names it. For an evolution its row does, under the digest and the sum |
| What each use reads: delay, dependence, candidates and the choice among them, whether it accepts what is pending | The answers are under the version of the operations. **If they change and it does not, nobody notices** |
| Provenance or identity of an input | A session that changes an input puts what follows in doubt, and its save ends those rows in the same transaction. The sum notices an older row. If `identity` changes under the same version, no saved value of which it says something else is used. **What rests on such a value is not looked at** |
| Observation, replacement, withdrawal | Only the log says them, with a digest over all entries before. The digest of the count covers the last entry |
| Topics that were watched and what was found | As for uses: the commit of the tick, and the version for the answers |

`run`, `waits`, `cost` and `size` are no part of a cause and are under the version too, and so are `is_editor` and `edits` of an evolution.

## What a complete check does

1. Read the row of the session. Check the format, then the digest.
2. Read every entry in order. Check number, digest, kind and content. Compare the last one with the row.
3. Work out which corrections count at each tick. Compare with the rows of the ticks, of which there must be one for each and no other.
4. Compare the digest of each checkpoint with its entry, and the content with the entry before that, with the checkpoint before, with the commits and replacements in the log, and with the other checkpoints. Refuse a row that no Checkpoint entry names. Report a missing one as not checked. Whether a result is right, only the operations can tell.
5. Add up the digests of these rows and compare with the row of the session. This notices a whole row from an earlier time. Rows and results are counted and added up in the same way, and a difference there costs time only. SQLite's `integrity_check` of the whole file notices what is out of order in the last three tables or missing in an index, and pages that are in the wrong tree.

A reader that follows the calls once more with the consumer's operations compares the commit after each with that of the entry.

Digests find damage. They are no protection against somebody who can write to the file.

## Fixture

[`session-4.db`](../tests/data/session-4.db) has two sessions, and [`session-4.txt`](../tests/data/session-4.txt) says what is in them. The values are binary64, little endian. Between them they have every kind that is written. They have no Verified with a finding other than 0 or made again from a checkpoint, no provenance apart from its cause and no wait for a declaration or a topic. [`read-log-refuses.py`](../scripts/read-log-refuses.py) makes some of these from it.
