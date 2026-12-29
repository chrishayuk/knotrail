# What a call is charged after an opening

Since v0.10.0. The code is in `src/compute/log/tables/owed.rs` and `src/compute/lost.rs`. What is not built or not tested yet is under [Still open](#still-open).

## The question

A memory limit ([`Options::held_ticks`](../src/compute/options.rs)) drops results. To compute one again is not new work: the call is charged for it as `Spent::restoring` and not as `Spent::logical`. A result that is in doubt because something changed is new work, and is charged.

A save writes a row for each result that is there. After an opening, a place without a row can be either: a result that a limit dropped before a save could take it, or one that was in doubt. In v0.9.0 one number for the whole session, `gaps` in `knotrail_derived`, says whether there is anything of the first kind. If so, all places without a row count as dropped, and work that was in doubt costs nothing. That happens with saves further apart than what is held, and with one correction further back than that.

## Two questions, kept apart

- **Lost** says how a change is followed. It stays exactly as it is. A place that is lost can lie under a result that holds. One that is in doubt can not, or the result above it would not hear of the next change and keep an old value.
- **Free** says only who pays. A place is free if it is lost and nothing says that it is owed.

**No path turns lost into in doubt because of the accounting.** If the accounting is not available, a place stays lost and is owed.

One type holds both, `Lost { places, owed }`, and answers `is_lost` and `is_free`. Owed is always part of the places. A place gets into it in two ways: a limit drops a result that holds, which is free, or an opening. So whatever takes a place out of `Lost` ends that it is free, and nobody has to remember it. Today that is: a change that marks it, a change of the graph that redirects (`redirect_rest`), `doubt`, `doubt_everything`, `release`, and `forget_marks` when an occurrence goes. A mistake here can charge too much, but not too little. `owed` is taken back with a trial or a probe, like the rest.

## What is written down

**The places that were in doubt when the session was saved,** and not those that were dropped. Both say the same, since each place without a row is one or the other. In doubt is the better one to write:

- It does not grow when something is dropped, however long the history.
- Another session that drops rows for room has nothing to write here. A row that goes was a result, and is free. So no save touches what belongs to another session, and nothing has to be joined. **There is one exception, after a refutation,** see [below](#after-a-refutation).
- If it says too much, too much is charged.

What is owed and not established yet has a mark of its own in the list. The next opening must not turn it into in doubt, and must not take what was in doubt for lost.

With a valid list, an opening makes the session what it was: the listed places are in doubt, all others without a row are lost and free. A row that is damaged is a lost result, and free.

## The table

`knotrail_dropped(owner, part, content, digest)`, optional, a table of its own.

- The owner is the digest of the first entry of the log.
- Part 0 is the head: the digest of the last entry of the log, the turn of the save, the commit and number of the occurrences that are marked at every tick, the number of entries, and the number and digest of each other part. An empty head says **not known**. The head is never deleted while the session is there.
- The other parts hold the entries: an end, a first tick, a kind and an occurrence. The kinds are in doubt, owed, and for each of the two an occurrence that is not among those marked at every tick.
- **They are in that order, so by tick and not by occurrence.** A range that reaches the last tick has no end and comes last. So whatever a new tick makes comes at the end of the list, and a change of an old tick stays in one place. Occurrences with the same range stand together. The range is written once, with their number and how far each is from the one before.
- A part ends after 4,096 entries, or after one that a hash of it chooses, about one in 2,048. So an entry in front of others changes few parts, and a save writes only those and the head. It still goes through the whole list to find them.
- Each digest covers a domain of its own, the owner, the part and the content.
- Ranges are in order, not empty, and those of one occurrence do not touch. None begins behind the last tick, and none lies where a row speaks. A range without an end goes on for the ticks to come, as a row does, so another tick changes nothing here.
- **Any breach voids all of it.** Never a part.

The turn is another number after each save of the session, by whatever version. v0.10 takes a random one each time, and v0.9.0 adds one. So a save by v0.9.0 makes the list out of date by itself. It is not tied to the rest of the row in `knotrail_derived`: another session changes that when it drops rows, and the list is still right then.

**Every save writes the list, also an empty one.** Another session, of whatever version, can drop a row for room later. That makes a gap, and without a list all that was in doubt would be free from then on.

**Nothing asked yet.** After an opening every occurrence of a commit can be in doubt at every tick. That is one mark in the head and no entry for each occurrence.

**Two counts.** Each change of a mark also counts the places. A save compares that with what the entries add up to, also in a release build. If they differ, the head says *not known*.

## For v0.9.0

If there is a gap, v0.10 sets the bit 2^32 in `gaps`. It is set and not added, so it does not add up. It also sets it when it drops a row of a session that has a list or had no gap before, and when the count of a session is damaged or all results are dropped. **`gaps` is never zero while anything is lost and has no row,** also if all of it is owed.

Tested with the released v0.9.0 (5d38d78), with the bit and a table that it does not know: open, demand, five changes with a save each, a second session that takes the room, `compact`, `backup`, `recover`, the audit and `integrity_check`. Statuses, values and charges are the same as without. It adds one to the number at each save, writes zero over it once everything is settled, starts again at one after it dropped all results, and shows the number to nobody. The number is one of 64 bits. To overflow it would take more than 10^18 saves.

v0.9.0 takes a gap to mean that all without a row is free. That stays so while v0.9.0 is the one that runs. If it restores something for nothing that was in doubt, and saves the row, v0.10 cannot see that.

## If the list does not fit

| What the file says | What has no row |
|---|---|
| `gaps` is zero | in doubt, charged, as before. The list is not needed. If there is none, and something else of the session was lost, such as the row of a tick, all that has no result then is charged |
| a gap and a valid list | in doubt if it is listed, otherwise lost and free |
| a gap, and the bit is there, or a row of this owner in whatever state, or no valid row of the session in `knotrail_derived` | **lost and charged** |
| no list, no bit, and a row or a result of the session is damaged, or its rows are not as many as were counted | **lost and charged**, also if `gaps` is zero: the list can be lost as well |
| a gap without a list, and the file has `knotrail_dropped` or `knotrail_doubt`, so v0.10 wrote to it | **lost and charged**: v0.9.0 can have begun its count anew after a list was lost |
| none of these: only v0.9.0 wrote to the file, and there never was a list | lost and free, as v0.9.0 does it |

Where lost work is charged, the session says so, and so does the audit, unless it refuses the damage itself. A refusal for want of budget names it as the reason.

**In a file that both versions write, a session that only v0.9.0 saved is charged for more once it has a gap.** Nobody can tell it from one that lost its list.

**One hole stays.** If both tables are lost, and v0.9.0 then takes room for another session or begins its count anew after all results were dropped, the file looks like one that only v0.9.0 ever wrote. Then work that was in doubt can be free, and the session does not say that it owes anything.

**A digest is no signature.** It shows damage. Whoever writes another list and computes its digests can make a call cost less, and no value changes by that.

**A damaged file that only v0.9.0 saved costs more than it did in v0.9.0,** since nobody can tell it from one that lost its list: all that has no whole row is charged. A whole one costs the same as there, also after v0.9.0 dropped results for room. What v0.9.0 made free that way stays free when v0.10 opens the file and saves a list. If such a result is that of the last tick, and its operation reads nothing that a new tick changes, the new tick has the same result, as in any session, and that is free too, for each new tick until it is computed. After `forget_results` in v0.9.0 there is no valid row of the session, so all is charged until it is saved again there. If only a result outside a limit on held ticks is damaged, opening with that limit does not look at it, and only what was in doubt is charged. Looking would mean reading every result of every whole file of v0.9.0.

### After a refutation

**If a result was found to be wrong in the file, another session that needs room changes no charge either.** Its save drops rows of this one and writes the new count of them into the row that says that this one recovered, but only if everything that this row names was right until then (T4 in [doubted learning](doubted-learning.md#the-table)). Nobody becomes trusted by it. Two things are not carried along, and then all that the session held is lost and charged after its next opening: what version 0.9.0 drops, and a save that drops rows because it has another result for the same cause. `Session::owes` says so, no value is wrong, and `Session::settle` ends it step by step.

**After `Sessions::forget_results` everything is charged again** for whoever opens a session, until it was computed and saved.

**Settling gets there in steps.** What is lost and charged is settled tick by tick, like all that is lost, and each step is charged and stays. So a budget for one step is enough to finish.

## Recovery and copies

A backup is a copy of the file, so the list goes along and still fits. `compact` does not touch it.

A recovery leaves the results out. It writes a head that says *not known* for each session, so nothing is free by mistake, also if v0.9.0 opens the new file first. More is charged then than without a recovery, and less only for [what the opening itself establishes](compute.md#checkpoints). A recovery by v0.9.0 takes the table along as it is. The results are gone, so there is no valid row for the session, and the third line of the table above holds.

## Damage

This list and `knotrail_doubt` do not lean on each other. Damage in one says nothing about the other.

- **Opening** goes by the table above, also if a page cannot be read.
- **A save** that meets an unreadable page is refused, as with every other table, and names this one. The way out is `Repository::recover`, which leaves the table out and says so as `Recovered::dropped_again`. The recovery of v0.9.0 refuses if any page cannot be read.

## Size

The list is as long as what is in doubt, which is in memory in the same form already. With evaluation on demand and nobody who asks, that is one range without an end for each run of occurrences. Many corrections far apart, with nobody who asks, make one range for each of them and each occurrence that they reach.

Measured with `cargo test --release --features compute,sqlite --test owed_size -- --ignored --nocapture`. All occurrences read the first one, evaluation is on demand, and the pages are those of the whole save:

| | 811 occurrences, 2,000 ticks, 100 held | 10,000 occurrences, 200 ticks, 20 held |
|---|---:|---:|
| **Nothing corrected:** the list | 50 bytes | 50 bytes |
| It writes for one more tick | 1 KB | 10 KB |
| Pages of that save, without a list and with it | 818 and 819 | 2,898 and 2,904 |
| **100 corrections far apart, nobody asked:** the list | 84 KB | 1.0 MB |
| It writes for one more tick | 4.8 KB | 36 KB |
| Pages of that save, without a list and with it | 816 and 825 | 2,788 and 2,806 |
| It writes for one more correction in the middle | 7.0 KB | 36 KB |

Reading a list of 1,000,000 ranges took 442 ms, and 420 ms when they were ordered by occurrence. Listing and sorting them for a save took 164 ms, and 23 ms before. The machine was busy, and these are the best of nine.

The head has 40 bytes for each part, and is written with each save. That is most of what a large list writes.

To be measured before anybody decides on a cap: 10,000 and 100,000 ticks, and corrections that reach occurrences far apart. A session with more in doubt than a cap would have to say *not known*, and that changes the charge.

## Tests

1. The twins compare charge and status without settling first, and without the case in which they cannot be told apart. Also with v0.9.0 as a writer in between, and with `compact` and `backup`.
2. A delayed reader without a row, below a result that has one. The list is damaged, the session opened, and a tick added. The values are those of a session that never stopped.
3. Each way out of `Lost`, with a save and an opening behind it.
4. Two sessions and little room: one drops rows of the other, before and after a correction there, and also if the other had something in doubt and nothing lost. With v0.9.0 as the one that drops them too.
5. The list damaged in each part, cut, copied from another session, out of date, unreadable. The same for `knotrail_doubt`, and each time the other one still serves.
6. A recovery without the list. Nothing is free. Settling ends under a budget for one step.
7. v0.9.0 opens, settles and saves, and v0.10 opens with something in doubt. v0.9.0 finds a refutation and drops all results.
8. More occurrences than any cap.
9. A probe that is taken back, a refused call, a save that is refused or loses the race.

10. Results that are dropped from outside between two saves of a session: by `forget_results`, by another session, by v0.9.0 and by a refutation.

## Still open

- A refusal for want of budget does not say yet that the reason is a list that does not fit. `Session::owes` says so when asked, and `Serving::charges_unknown` in the audit.
- Of the tests above, the twins (1) run without v0.9.0 as a writer. The list damaged in memory is tested byte by byte (5), not in a file. Of 10 there is only `forget_results`. 2, 3, 4, 6, 7, 8 and 9 are not written.
- Sizes are measured up to 2,000 ticks, and there is no cap. `Changed::bytes` and the limit on the bytes of a save do not count the list.
- A probe or a refused call notes what it reached as changed. The next save drops those rows, and the results are computed again.
