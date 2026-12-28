# Bytes of a saved session

This describes every byte of a session that is saved in SQLite, so that a reader can be written without looking at the Rust code. [`scripts/check-log.py`](../scripts/check-log.py) is such a reader, and [`scripts/read-log.py`](../scripts/read-log.py) is a second one, written from this page alone by somebody who had seen neither the first nor the code. **It is part of v0.9 and not released.** What a session is told and what follows from that is in [compute](compute.md#the-log).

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
| `knotrail_placed` | `session`, `node`, `first`, `until`, `provenance`, `digest`, `result` | One for each occurrence and span of ticks at which one result holds |
| `knotrail_result` | `number`, `cause`, `codec`, `kind`, `identity`, `digest`, `holders`, `value` | One for each result of a codec, whichever sessions use it. `cause` and `codec` together are unique |
| `knotrail_derived` | `session`, `turn`, `rows`, `sum`, `bytes`, `gaps`, `digest` | One for each session, and one with `session` 0 for all results |

**The columns stand in this order, and the one that can be long is the last,** because SQLite walks through all pages of a long value to reach a column behind it, so that digests can be read without the values.

`name` is TEXT. `entry`, `content` and `digest` are BLOB, and a digest has 32 bytes. `provenance`, `cause`, `identity` and `sum` are BLOB with 32 bytes, and `value` is a BLOB. All others are INTEGER. Only `provenance` can be NULL. A database of this library has other tables beside these, which a reader leaves alone.

The log has authority. The rows of the session and its ticks follow from it and from the graphs, except for the branch and the index. **The last three tables are [derived](#results-and-where-they-hold).** Losing any row of them costs time and nothing else.

These tables stand in the repository of the graphs, whose table of features then has `sessions` with version 1. Whoever does not know them can read the repository and must not write to it, because a compaction has to keep every commit that a session names. The log names all of them for a session. For an evolution those that its ticks ran on are only in `knotrail_tick`, so **a compaction has to refuse unless all these rows are whole and add up to the sum in the row of the session.**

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
| 1 | Begin | Pin of the lineage, text with the name of the session, a [contract](#a-contract). The commit of the entry is where the session began |
| 2 | Observe | u64 tick, u64 number of values, and for each the u64 occurrence and a blob |
| 3 | Observe late | u64 tick, u64 occurrence, a blob. Nothing writes this yet |
| 4 | Replace | u64 tick, u64 occurrence, an optional blob. Without one the result is restored |
| 5 | Withdraw | u64 tick, u64 occurrence |
| 6 | Reinstate | u64 tick, u64 occurrence |
| 7 | Revise | u64 first tick that runs on the commit of the entry, an optional pin. Zero means every tick, and the number of ticks only those to come |
| 8 | Rebase | Pin of the commit that an evolution starts from now. The commit of the entry is what it learned from there |
| 9 | Contract | The contract that holds from here on. Nothing writes this yet |
| 10, 11, 12 | Checkpoint, verified, cut | Reserved. Their content is not defined, so a reader refuses them by name |

- The first entry is a Begin, and no other is.
- The ticks of Observe count from zero without gaps. Its occurrences are in strictly ascending order.
- Every other tick is one that an entry before has observed. The first tick of a Revise can also be the number of ticks so far.
- The blobs are what the consumer's codec wrote. This page says nothing about them.
- The pin of a Revise is something that the consumer keeps, for example a receipt. It is stored and never followed.
- Any other kind is refused by its number.

**The logical limit** is `Budget::logical` as it was when the call was accepted, and that of the first entry the one that the session began under. It is there so that a later correction does not buy more work for an old call than its caller allowed. **For now it is only stored and read back.** Making a session again from its log does not hold any call to it. That is a later step. Physical limits are not recorded, because what they refuse depends on what is cached. Neither is `Options::operations`.

For now each accepted call is one entry. **Nothing may rely on that.** A later version can write one entry for several revisions of a session that were published as one. It has to give that entry a kind of its own, the row of the session another `format` or the repository a feature with the need `read`, so that whoever does not know it refuses it by name.

Calls that were refused, probes, and calls that only compute leave no entry.

An entry names only commits that are in the repository. A session that followed one which is not there cannot be saved until it is.

### A contract

A blob, and in it a blob with `"knotrail.contract.1"`, the pin of the operations, the pin of the codec and the optional pin of the numerical rules. These are `Operations::version`, `Codec::version` and `Operations::numerics`. A reader refuses any other text at the front as another format.

**A reader compares every contract in the log with its own before it decodes any value,** also one that a later entry names, and refuses another one by the part that differs. The bytes of 5 as a little-endian number are 360287970189639680 to a big-endian codec, and nothing in the bytes shows it. The versions are the only protection: a codec that reads the same bytes as other values and keeps its version is not noticed.

## The row of a session

`format` is 4. A reader refuses any other number before it reads the rest. The digest is that of `"knotrail.session.4"`, then the name as a text, so with its length, and then the content as it is, without a length.

| Content | Must be |
|---|---|
| u8 | 1 for an evolution, 0 for any other session |
| u64 version of the rules for [causes](causes.md) | 2 |
| Contract | The one that the log names last |
| Optional pin | The name of all methods that the results were made under, from `Methods::name`. Under another one, or if only one side has one, a reader uses no row of `knotrail_placed`, and derives the graphs of an evolution again |
| u64 number of entries | That of the log, at least 1 |
| Pin | The digest of the last entry |
| u64 number of ticks | The number of Observe entries |
| u64 longest delay | At least the longest delay of any use at any tick. A reader without the graphs cannot check it and skips it |
| Optional text | The branch that the session follows |
| Pin | The commit of the last entry |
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

For a session the commit of a tick follows from the log. It is the commit of the entry **before** the Observe of that tick, because an entry names the commit for the next tick. A later Revise that reaches the tick puts its own commit in place of that. For an evolution it follows from the operations. A reader without them can check only that the tick to come has the commit of the last entry and that tick 0 has the commit the evolution began with, or that of its last Rebase.

**The row of the session says whether it is an evolution. The log alone does not say it outright.** A Revise is only in the log of a session. A Rebase is only in that of an evolution, and so is any other entry that is no Revise and names another commit than the entry before it, because only an evolution learns. A row that says something else than such an entry is refused.

## Results and where they hold

A row of `knotrail_placed` says that one result holds for the occurrence `node` from the tick `first` up to and without `until`. The largest signed number as `until` means that it also holds at the ticks to come, until something puts it in doubt. Spans of one occurrence do not overlap. **Where no row says anything, the result is in doubt.** It is looked for by its cause, and computed if it is not there.

`result` is the `number` of a row in `knotrail_result`. `provenance` is NULL if it is the same as the cause. The digest is that of `"knotrail.placed.4"`, the digest of the first entry of the log, the u64 occurrence, `first` and `until` as 8 bytes each, the cause of the result and the provenance. So neither a row of another session nor one that names another result passes.

A result has `kind` 0 if it is a value: `value` is what the codec wrote, and `identity` what `Operations::identity` gives for it. Its `kind` is 1 if the operation waits. `identity` is zero then, and `value` holds what it waits for, one after the other: a u8 0 for an observation, 1 and a u64 for a use, 2 for a declaration, 3 and a pin for a topic. The digest is that of `"knotrail.result.4"`, the pin of the codec, the cause, `kind` as 8 bytes, the identity and the value. `codec` is the first eight bytes of the pin of the codec as a signed number, little endian. The cause does not depend on how a value is written, so sessions with two codecs have a result each. `holders` is how many rows of `knotrail_placed` name it.

A row whose digest does not match says nothing, and neither does one that names a result that is gone. The next save writes all rows of that session anew.

**What a save does to them.** In the transaction that adds the entries of the log, every row that speaks for a place that changed is ended or dropped. Only then are new ones added, as far as there is room. A program that adds entries and knows nothing of results has to do the first part too, or drop all rows of the session.

**A save knows which rows it has to find.** SQLite says nothing if rows are out of order in their tree or missing in an index: it finds fewer of them. So whoever ends rows of an occurrence compares what the search by occurrence finds with what the index by `until` says, or with all rows of the session, read in order and compared with their count. Each statement has to change as many rows as it should. If something does not fit, or SQLite calls one of these three tables malformed, nothing is written, and the save begins once more in a new transaction. That one reads everything again, since somebody else can have written meanwhile. It asks SQLite's `integrity_check` for the whole file, drops all rows of the three tables if these are still damaged and nothing else is, and writes the rows of this session anew. Before the commit the same check has to find nothing. The other sessions find no count then, and do the same when they are saved next.

`knotrail_derived` counts: `rows`, their `bytes` and in `sum` their digests added up as for the ticks, four u64 one after the other. A row of `knotrail_placed` counts as 72 bytes, or 104 with a provenance, and a result as 121 bytes and its value. `turn` goes up with each save of the session that wrote results. Whoever finds another number than after his own last save writes all rows anew. The digest is that of `"knotrail.derived.4"`, `session` as 8 bytes, the digest of the last entry of the log of that session, or 32 zero bytes for the row of the results, and `turn`, `rows`, `sum`, `bytes` and `gaps`, each number as 8 bytes. All `bytes` together stay below the limit that the consumer sets. The results that no row names go first, then the rows whose span ends earliest.

**`gaps` says whether a result can rest on one that is in doubt and changes by itself.** An occurrence that reads an earlier tick has a new result at each tick. A result above it that holds at the last tick then does not hold at the next one, although nobody touched it. So `gaps` is zero only if every result that held at the last tick when the session was saved still has its row, and nothing in doubt was under one that held. A save counts from there: each row with an open `until` that is dropped for room adds one, in the row of the session it belonged to. Its value means nothing else.

**Whoever opens a session must not use any of its rows unless all of them together are what `knotrail_derived` says of them,** in number, bytes and sum, they come in the order of `node` and `first` without overlapping, and that row is there with a right digest. A row can be whole and still be wrong: an older one can speak for a tick at which it was closed since. Without the rows every result is in doubt, and can still be found by its cause. That is always right, because a cause names all that a result follows from.

If the rows are right, every result that rests on an occurrence that reads an earlier tick is undermined if `gaps` is not zero, or if any single row or its result is missing or damaged. It holds at the ticks that it is saved for. At the next tick everything above such an occurrence is in doubt, also if that occurrence itself is in doubt already. A program that ends or drops rows without adding all new ones has to raise `gaps`.

## What says that something can be used

**No missing, damaged or inconsistent derived state may change a result without a refusal, and that includes what tells whether it is valid.** So everything that says that something is complete, current or absent is one of three. It can be **checked** by itself, it can be **made again** from what has authority, or it is **doubted**, which means that whoever cannot establish it takes the more expensive way.

| What | Says that | Which | If it is wrong |
|---|---|---|---|
| No row in `knotrail_placed` | A result is not known to hold | Doubted | It is looked for by its cause or computed |
| `first`, `until` and `result` of a row | A result holds at these ticks | Checked by the digest of the row, and against older rows by `sum` | One damaged row says nothing. If the sum differs, no row does |
| `rows`, `bytes`, `sum` | These are all rows, and no older ones | Checked against the rows, and by the digest of their row | No row is used |
| `gaps` | No result that holds can rest on one in doubt | Checked by the digest, which covers the last entry of the log. Else doubted | No row is used |
| `turn` | Nobody else saved results since | Checked by the same digest. Else doubted | The next save writes all rows anew |
| No row in `knotrail_derived` | Nothing | Doubted | No row is used |
| The order of rows in a tree, and an index | That a search finds what is there | Checked by what a save has to find, and at opening by order, count and sum. All of it only by the audit | A row that is missed is doubted. If it is in the way of a save, the last three tables are dropped |
| The row of the results there | How much room they take | Made again by counting them | A save counts again. No answer rests on it |
| `cause`, `codec` and `digest` of a result | This is the result of that cause | Checked by the digest, with the whole pin of the codec | It is missing |
| `holders` | Who needs a result | Made again by counting. Only what goes first when room is short rests on it | A result goes too early, or too late |
| The rows of ticks | On which commit a tick ran, and what counts there | Checked by digest, by the sum in the row of the session and by their number. Made again from the log | They are written anew, those of others in order beside them. An evolution learns again, and until then a compaction is refused |
| The row of a session | Where the log ends, and that sum | Checked by its digest and against the log | The session is refused by name |
| The name of the methods in it | Which methods made all these results, and the graphs of an evolution | Checked by the digest of the row, compared at opening. That it names what the consumer does is trusted | No row is used. An evolution whose ticks then ran on other commits is refused |
| `delay` in it | How far back a use reaches | Nobody relies on it | Nothing |
| `index` in it | Who reads what in that graph | Checked: it is found by its pin and names the graph and the version of the operations | The graph is read instead |

A log that ends too early together with an older row of its session is an older file, and nothing in it says otherwise.

**The repair** for derived data that the audit refuses is `Sessions::forget_results`. It drops the last three tables, and the next save of each session writes again what it knows. Until then the audit still finds no count. Opening and saving a session repairs its own rows as well, and a save that meets damage in these tables does by itself what this call does.

**Damage that no save meets can stay in the file.** An index that does not find a result is one case: the result is computed and stored again, within the limit in bytes. This costs time and changes no answer, neither after further saves nor in a backup. Only the audit names it, and `Sessions::forget_results` removes it.

**Dropping rows must never make a file worse.** SQLite gives back every page that a tree names, also one that belongs to another tree, and reports no error. So from the moment that a save notices damage in what is derived, and always in `forget_results`, SQLite first checks all pages, the list of free ones and every tree. Before that nothing more is dropped or written over, and nothing is committed before the same check finds nothing. Rows are repaired only if every message is about the order, the entries of an index or the contents within the last three tables or the rows of ticks. Results are dropped, and rows of ticks are put in order and made again from the log. A page that is named twice, one that nobody names, damage in any other table and any message that is not known are refused as `Failed::File`, with the first message of SQLite, and nothing is written.

**After this refusal nothing at all may be written to the file, compactions included, by any process.** The open `Repository` remembers it in memory. From then on it refuses every write by the same name: saves, `forget_results`, publications, notes, branches and `compact`, as `Failed::File` or `Failure::File`. Reading, the audit and `backup` go on, since they are the ways out. Nothing is marked in the file. So another process, or a repository that is opened anew, finds out for itself when it meets the damage, and until then its writes can make the file worse. A compaction always finds out: it checks the whole database in the transaction that drops the rest, refuses any damage as `Failure::File` and repairs nothing. If only results or rows of ticks are damaged, the `Repository` stays open for writes, and `forget_results` makes the compaction possible again. `tables::save` works in a transaction of the caller, who has to keep to this himself.

Rows that end and results that no longer fit are dropped by healthy saves without this check, because it reads the whole file.

**A save reads the whole log of its session.** SQLite says that a row was written also if no search comes past it, and an entry from an earlier save can have changed. So before the commit, and after all else is written, a save reads all entries in order, as whoever opens the session does, follows the digests from the first to the last, and searches for the first entry, each new one and the row of the session. If an entry is missing, out of order or another one, new or old, the save is refused as `Unread::Damaged` and writes nothing, and the session in memory goes on. It does not hold the entries that were saved before, so it cannot be saved whole in another repository.

This takes longer the longer the log is. A save of one more tick, in ms, least and median of 21, and in million instructions. Built for tests and measured once with [`tests/saving_cost.rs`](../tests/saving_cost.rs) on a busy Mac with 16 cores, whose load went from 36 at the start to 10 at the end. So the times are rough:

| Entries | 82 bytes each | 4,170 bytes each |
|---:|---:|---:|
| 1,000 | 0.48, 0.57 (3.6) | 3.68, 4.22 (22) |
| 10,000 | 3.57, 5.60 (28) | 33.97, 38.18 (197) |
| 100,000 | 34.29, 44.24 (277) | 290.92, 297.06 (1,866) |

Each save reads the whole history again, so saving after every tick costs more with every tick. **A long run saves every so many ticks.** A stop then loses the ticks since the last save.

**The rows of ticks are made from the log and can be made again.** A save that meets a lost one makes all of them again. It does not look for one that it does not need, so such a row can stay lost. That costs nothing under the methods that the session was saved with. **An evolution opened under other methods is refused then,** as `Failed::Tick` or `Failed::Ticks`, because only these rows say what its ticks ran on. Opening it under its own methods and saving it makes them again. If nobody has these methods any more, it stays refused.

**What a save does not notice in the log:**

- **Damage that comes after the save.**
- **Damage below pages that SQLite has in memory.** A connection does not read a page again that it read before and that no other connection changed through SQLite. If the file is damaged below it, a save by this connection can succeed although whoever reads the file is refused.

**One kind of damage is not noticed by a save.** If a tree of results names a page of another tree of the same kind, for example of the log, and nothing contradicts itself, a save can put its rows into that page. Then other sessions can be lost. Only a check of the whole file shows this, and no call makes one by itself, except the audit and the repair.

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
| Provenance or identity of an input | A session that changes an input puts what follows in doubt, and its save ends those rows in the same transaction. The sum notices an older row. **If `identity` changes under the same version, nobody notices** |
| Observation, replacement, withdrawal | Only the log says them, with a digest over all entries before. The digest of the count covers the last entry |
| Topics that were watched and what was found | As for uses: the commit of the tick, and the version for the answers |

`run`, `waits`, `cost` and `size` are no part of a cause and are under the version too, and so are `is_editor` and `edits` of an evolution.

## What a complete check does

1. Read the row of the session. Check the format, then the digest.
2. Read every entry in order. Check number, digest, kind and content. Compare the last one with the row.
3. Work out which corrections count at each tick. Compare with the rows of the ticks, of which there must be one for each and no other.
4. Add up the digests of these rows and compare with the row of the session. This notices a whole row from an earlier time. Rows and results are counted and added up in the same way, and a difference there costs time only. SQLite's `integrity_check` of the whole file notices what is out of order in the last three tables or missing in an index, and pages that are in the wrong tree.

A reader that follows the calls once more with the consumer's operations compares the commit after each with that of the entry.

Digests find damage. They are no protection against somebody who can write to the file.

## Fixture

[`session-4.db`](../tests/data/session-4.db) has two sessions, and [`session-4.txt`](../tests/data/session-4.txt) says what is in them. The values are binary64, little endian. Between them they have every kind that is written.
