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
| `knotrail_session` | `id`, `name`, `format`, `content`, `digest` | One for each session. Names are unique |
| `knotrail_log` | `session`, `number`, `entry`, `digest` | One for each entry. `session` is the `id` |
| `knotrail_tick` | `session`, `tick`, `content`, `digest` | One for each tick, without gaps |

`name` is TEXT. `entry`, `content` and `digest` are BLOB, and a digest has 32 bytes. All others are INTEGER. No column is ever NULL. A database of this library has other tables beside these, which a reader leaves alone.

The log has authority. The other two follow from it and from the graphs, except for the branch.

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

Calls that were refused, probes, and calls that only compute leave no entry.

### A contract

A blob, and in it a blob with `"knotrail.contract.1"`, the pin of the operations, the pin of the codec and the optional pin of the numerical rules. These are `Operations::version`, `Codec::version` and `Operations::numerics`. A reader refuses any other text at the front as another format.

**A reader compares every contract in the log with its own before it decodes any value,** also one that a later entry names, and refuses another one by the part that differs. The bytes of 5 as a little-endian number are 360287970189639680 to a big-endian codec, and nothing in the bytes shows it. The versions are the only protection: a codec that reads the same bytes as other values and keeps its version is not noticed.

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

For a session the commit of a tick follows from the log. It is the commit of the entry **before** the Observe of that tick, because an entry names the commit for the next tick. A later Revise that reaches the tick puts its own commit in place of that. For an evolution it follows from the operations. A reader without them can check only that the tick to come has the commit of the last entry and that tick 0 has the commit the evolution began with, or that of its last Rebase.

**The log does not say outright whether it is that of a session or of an evolution.** A Revise is only in that of a session. A Rebase is only in that of an evolution, and so is any other entry that is no Revise and names another commit than the entry before it, because only an evolution learns. If a log has none of these, a reader takes the rule for sessions as long as no entry corrects anything, and leaves the commits in between unchecked otherwise. Whoever makes the session again knows which of the two it is, and gives its own code.

## What a complete check does

1. Read the row of the session. Check the format, then the digest.
2. Read every entry in order. Check number, digest, kind and content. Compare the last one with the row.
3. Work out which corrections count at each tick. Compare with the rows of the ticks, of which there must be one for each and no other.
4. Add up the digests of these rows and compare with the row of the session. This notices a whole row from an earlier time.

A reader that follows the calls once more with the consumer's operations compares the commit after each with that of the entry.

Digests find damage. They are no protection against somebody who can write to the file.

## Fixture

[`session-4.db`](../tests/data/session-4.db) has two sessions, and [`session-4.txt`](../tests/data/session-4.txt) says what is in them. The values are binary64, little endian. Between them they have every kind that is written.
