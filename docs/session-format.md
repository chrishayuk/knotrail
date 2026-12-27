# Bytes of a saved session

This describes every byte of a session that is saved in SQLite, so that a reader can be written without looking at the Rust code. [`scripts/check-log.py`](../scripts/check-log.py) is such a reader, and [`scripts/read-log.py`](../scripts/read-log.py) is a second one, written from this page alone by somebody who had seen neither the first nor the code. Its part about checkpoints came later. Its author had seen parts of the first reader, but not the code. What the page left open or had wrong there was then answered from the code and corrected here. **It is part of v0.9 and not released.** What a session is told and what follows from that is in [compute](compute.md#the-log).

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
| `knotrail_session` | `id`, `name`, `format`, `content`, `digest` | One for each session. Names are unique |
| `knotrail_log` | `session`, `number`, `entry`, `digest` | One for each entry. `session` is the `id` |
| `knotrail_tick` | `session`, `tick`, `content`, `digest` | One for each tick, without gaps |
| `knotrail_checkpoint` | `session`, `number`, `content` | At most one for each Checkpoint entry. `number` is that of the entry |

`name` is TEXT. `entry`, `content` and `digest` are BLOB, and a digest has 32 bytes. All others are INTEGER. No column is ever NULL. A database of this library has other tables beside these, which a reader leaves alone.

The log has authority. The others follow from it and from the graphs, except for the branch. The row of a checkpoint may be missing, since a session can always be made again without it.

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
| 11 | Verified | u64 number of the entry of a checkpoint, the pin of that checkpoint, u64 number of the entry it was made again from, u8 finding, what the finding says, text with who compared. The finding is 0 if both agree, and says nothing more. It is 1 if a tick ran on another commit, and says u64 tick, the pin in the checkpoint and the pin that came out. The tick can be the one to come. It is 2 if a result is another one, is missing or should not be there, and says u64 tick and u64 occurrence |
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

Calls that were refused, probes, and calls that only compute leave no entry.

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
| u64 number of entries | That of the log, at least 1 |
| Pin | The digest of the last entry |
| u64 number of ticks | The number of Observe entries |
| u64 longest delay | At least the longest delay of any use at any tick. A reader without the graphs cannot check it and skips it |
| Optional text | The branch that the session follows |
| Pin | The commit of the last entry |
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

## What a complete check does

1. Read the row of the session. Check the format, then the digest.
2. Read every entry in order. Check number, digest, kind and content. Compare the last one with the row.
3. Work out which corrections count at each tick. Compare with the rows of the ticks, of which there must be one for each and no other.
4. Compare the digest of each checkpoint with its entry, and the content with the entry before that, with the checkpoint before, with the commits and replacements in the log, and with the other checkpoints. Refuse a row that no Checkpoint entry names. Report a missing one as not checked. Whether a result is right, only the operations can tell.
5. Add up the digests of these rows and compare with the row of the session. This notices a whole row from an earlier time.

A reader that follows the calls once more with the consumer's operations compares the commit after each with that of the entry.

Digests find damage. They are no protection against somebody who can write to the file.

## Fixture

[`session-4.db`](../tests/data/session-4.db) has two sessions, and [`session-4.txt`](../tests/data/session-4.txt) says what is in them. The values are binary64, little endian. Between them they have every kind that is written. They have no Verified with a finding other than 0 or made again from a checkpoint, no provenance apart from its cause and no wait for a declaration or a topic. [`read-log-refuses.py`](../scripts/read-log-refuses.py) makes some of these from it.
