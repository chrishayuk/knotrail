# What a call is charged after an opening

Design for v0.10.0. Nothing of it is built. It is the last planned addition to the file for that release.

## The question

A memory limit ([`Options::held_ticks`](../src/compute/options.rs)) drops results. To compute one again is not new work: the call is charged for it as `Spent::restoring` and not as `Spent::logical`. A result that is in doubt because something changed is new work, and is charged.

A save writes a row for each result that is there. After an opening, a place without a row can be either: a result that a limit dropped before a save could take it, or one that was in doubt. Today one number for the whole session, `gaps` in `knotrail_derived`, says whether there is anything of the first kind. If so, all places without a row count as dropped, and work that was in doubt costs nothing. That happens with saves further apart than what is held, and with one correction further back than that.

## Two questions, kept apart

- **Lost** says how a change is followed. It stays exactly as it is. A place that is lost can lie under a result that holds. One that is in doubt can not, or the result above it would not hear of the next change and keep an old value.
- **Free** says only who pays. A place is free if it is lost and nothing says that it is owed.

**No path turns lost into in doubt because of the accounting.** If the accounting is not available, a place stays lost and is owed.

One type holds both, `Lost { places, owed }`, and answers `is_lost` and `is_free`. Owed is always part of the places. A place gets into it in two ways: a limit drops a result that holds, which is free, or an opening. So whatever takes a place out of `Lost` ends that it is free, and nobody has to remember it. Today that is: a change that marks it, a change of the graph that redirects (`redirect_rest`), `doubt`, `doubt_everything`, `release`, and `forget_marks` when an occurrence goes. A mistake here can charge too much, but not too little. `owed` is taken back with a trial or a probe, like the rest.

## What is written down

**The places that were in doubt when the session was saved,** and not those that were dropped. Both say the same, since each place without a row is one or the other. In doubt is the better one to write:

- It does not grow when something is dropped, however long the history.
- Another session that drops rows for room has nothing to write here. A row that goes was a result, and is free. So no save touches what belongs to another session, and nothing has to be joined.
- If it says too much, too much is charged.

In an opened session, what is owed and not yet established counts as in doubt for the next save.

With a valid list, an opening makes the session what it was: the listed places are in doubt, all others without a row are lost and free. A row that is damaged is a lost result, and free.

## The table

`knotrail_dropped(owner, part, content, digest)`, optional, a table of its own.

- The owner is the digest of the first entry of the log.
- Part 0 is the head: the digest of the last entry of the log, the turn of the save, the number of ranges, and the digest of each other part. Or it says **not known**.
- The other parts hold ranges of ticks for runs of occurrences, at most 4 KB each. A save writes only the parts that changed.
- Each digest covers a domain of its own, the owner, the part and the content.
- Ranges are in order, not empty, and do not overlap. None begins behind the last tick, and none lies where a row speaks. A range without an end goes on for the ticks to come, as a row does, so another tick changes nothing here.
- **Any breach voids all of it.** Never a part.

The turn goes up with each save of the session, by whatever version, and is a random number after the results were dropped or their count was damaged. So a save by v0.9.0 makes the list out of date by itself. It is not tied to the rest of the row in `knotrail_derived`: another session changes that when it drops rows, and the list is still right then.

**A save writes the list whenever something is in doubt, also if nothing is lost.** Another session, of whatever version, can drop a row for room later. That makes a gap, and without a list all that was in doubt would be free from then on. Only if nothing is in doubt and nothing is lost there is no list, and an old one is deleted. Then all that a later gap can mean is a result that was dropped.

## For v0.9.0

If there is a gap, v0.10 always writes the list, if need be an empty one, and sets the bit 2^32 in `gaps`. It is set and not added, so it does not add up.

Tested with the released v0.9.0 (5d38d78), with the bit and a table that it does not know: open, demand, five changes with a save each, a second session that takes the room, `compact`, `backup`, `recover`, the audit and `integrity_check`. Statuses, values and charges are the same as without. It adds one to the number at each save, writes zero over it once everything is settled, starts again at one after it dropped all results, and shows the number to nobody. The number is one of 64 bits. To overflow it would take more than 10^18 saves.

v0.9.0 takes a gap to mean that all without a row is free. That stays so while v0.9.0 is the one that runs. If it restores something for nothing that was in doubt, and saves the row, v0.10 cannot see that.

## If the list does not fit

| What the file says | What has no row |
|---|---|
| `gaps` is zero | in doubt, charged, as before. The list is not needed |
| a gap and a valid list | in doubt if it is listed, otherwise lost and free |
| a gap, and the bit is there, or a row of this owner in whatever state, or no valid row of the session in `knotrail_derived` | **lost and charged** |
| none of these: v0.9.0 wrote it, and there never was a list | lost and free, as v0.9.0 does it |

In the last two cases the session says so, and so does the audit. A refusal for want of budget names it as the reason.

**One hole stays.** If somebody deletes the list, and v0.9.0 begins its count anew, the file looks like one that never had a list. Then work that was in doubt can be free.

**Settling gets there in steps.** What is lost and charged is settled tick by tick, like all that is lost, and each step is charged and stays. So a budget for one step is enough to finish.

## Recovery and copies

A backup is a copy of the file, so the list goes along and still fits. `compact` does not touch it.

A recovery leaves the results out. It writes a head that says *not known* for each session, so nothing is free by mistake, also if v0.9.0 opens the new file first. More is charged then than without a recovery, and never less. A recovery by v0.9.0 takes the table along as it is. The results are gone, so there is no valid row for the session, and the third line of the table above holds.

## Damage

This list and `knotrail_doubt` do not lean on each other. Damage in one says nothing about the other.

- **Opening** goes by the table above, also if a page cannot be read.
- **A save** that meets an unreadable page is refused, as with every other table, and names this one.
- **Open point.** The message must name a way out that works. `Repository::recover` copies the whole file first, and so it refuses a page that cannot be read, also one of a table that it leaves out. v0.9.0 has that limit with saved results too. Either the recovery of v0.10 learns to do without the optional tables, or a save may leave this one alone and say so.

## Size

The list is as long as what is in doubt, which is in memory in the same form already. With evaluation on demand and nobody who asks, that is one range without an end for each run of occurrences. Many corrections far apart, with nobody who asks, make one range for each of them and each occurrence that they reach.

To be measured before anybody decides on a cap: bytes and pages for each save with and without the list, at 2,000, 10,000 and 100,000 ticks, for 811 and 10,000 occurrences, dense and with fragmented corrections. A session with more in doubt than a cap would have to say *not known*, and that changes the charge.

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

The test `what_was_in_doubt_beside_a_gap_is_restored_for_nothing` and the one beside it state the wrong charge on purpose. They are turned round with this.
