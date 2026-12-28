# Opening a long session within limits on memory

A design for v0.10.0 of 2026-12-28. Engine and Runahead have read it and agree. An independent review is still to come, and nothing is built. It is from reading ea9d616. Nothing here is measured, except the two figures that Runahead measured at 2,000 dense ticks: opening takes 103 MB, training 30.5 MB.

**The rule:** whatever opening does not hold is lost or filed, by its type. It is never absent. No format changes and no new option.

## What opening reads, in this order, in one read transaction

| | Today | Proposed |
|---|---|---|
| 1. Session row, first and last entry | Read | The same |
| 2. Commit of each tick | All held | The same. 32 bytes a tick |
| 3. Rows of results | Each decoded with its result and held | Each row still checked by its digest, its order and the tally. The result is read and decoded only if the row reaches into the ticks that are kept: the latest `held_ticks`, or as many as the longest delay reads back if that is more. The session row names that delay, also in a file of v0.9.0. For the others only the range is kept, and joined with its neighbour |
| 4. Log | All bytes held, then all decoded a second time | One pass that checks number, chain and end. An observation goes to the evidence at once, and beyond `held_evidence` only its number and digest stay. All other entries are kept |
| 5. Checkpoints | All contents held, then all results that count | Each is read and checked alone. Its digest, methods, predecessor and commits stay. Results are read again one checkpoint at a time, and only those within `held_ticks` are kept, counted back from the tick from which the session goes on. If graphs are learned again, that is the tick of the checkpoint |
| 6. Graphs, after the transaction | Every commit read into the store, which lets none go meanwhile | In groups, with `Store::trim` after each |

## What stays in memory

- Results: `Options::held_ticks`. Evidence: `Options::held_evidence`. Graphs: `Store::hold_at_most`. Without these limits all is held, as in v0.9.0, but the log is no longer there twice.
- **Still growing with ticks:** 40 bytes for number and digest, 32 for the commit, and copies of the commits while opening. That is at least 7 MB at 100,000 ticks. A running session has the first two as well. **So memory is not completely bounded, and no document may say that it is,** before this is gone in v0.10.1.
- Still growing with their number: corrections, checkpoint heads, ranges that do not join. One checkpoint and one entry have to fit whole.
- **Open until it is joined with the limit within a call** (v0.10/limit-in-call): opening that has to learn graphs again, because a commit or a tick row is lost or the methods changed. It comes in where `open_evolution` calls `Evolution::resume`.

## What is checked when

- At opening, as today: the whole log, every tick row, every result row with the tally, every checkpoint by its digest.
- **Later than today:** the content of a result outside `held_ticks`. It is checked when it is looked up by its cause. If it is damaged it is computed again, as today, but `Sessions` counts it then and not at opening. `knotrail audit` finds it at any time.
- **Checkpoints and evidence are excluded from that,** since they may be impossible to replace. Every value of a checkpoint that counts is still decoded and compared at opening, also one that is then not kept. So one that cannot be read refuses the opening as `Unmade::Value`, as today.
- Evidence that was filed is compared with the digest in memory when it is read again: `Damaged` or `Unread`, and the call changes nothing. This exists already.
- Which refusal comes first stays the same: damage anywhere in the log, then another contract, then a value that the codec cannot read. So the pass remembers the first such value and goes on to the end.

## Progress, and what is left

The rule of the user: every resumable computation makes measurable progress, finishes, or says why it cannot.

- Opening does not stop and go on. It finishes, or it is refused and nothing has changed. **A refusal by `Budget::stop` has to say how far it came,** as entries or rows of how many. Today `Stopped` says nothing, so a caller whose deadline is always too short cannot tell.
- What opening leaves out is lost, and it says so: from which tick on results are here, and in how many ranges they are not.
- No limit is too small to open with. Evidence and graphs are then read again more often, and as many ticks as the longest delay always stay. What does not fit a limit but has to be there is reported with its size.
- **To be settled with Runahead:** `settle` promises that each lost tick that it restores stays, so that under `Options::restoring` the next call goes on where this one ended. By reading, `held_ticks` drops old ticks after every call. Then the next call begins with the same ticks again and never finishes. This is so without opening too, but opening makes it common. It begins with a test that fails.

## Where it could go wrong

**Lost or in doubt.** A row that was left out marks exactly its own range as lost. Marking everything would charge other work after a file that was saved without a limit, and **what a call is charged must not depend on a memory limit.** A range that reaches the last tick also has to sort the readers of delays, as `State::lose` does. It must not count as a change either, or the next save writes it anew.

## Prepared for doubted learning

Reading the log, the rows and the checkpoints are separate calls, since a Doubtful session takes no saved result. What picks the checkpoints that count takes the lowest entry that may count, 0 for now.

## Files of v0.9.0

They need nothing. The tables, digests and sums are the same, and nothing is written at opening.

## Tests that would refute it, written first

1. Peak of live memory at opening with 2,000 and 10,000 ticks and the same limits, dense and sparse, with and without checkpoints. It may differ by a stated number of bytes a tick. This has to fail on ea9d616.
2. Twins over random histories with delays, corrections, checkpoints and restarts, one opened with limits and one without: same answers, causes, provenances, commits, logical work and log. Among them a delay that an edit made shorter. Files saved with and without a limit.
3. Every kind of row deleted, changed, exchanged or put back to an older whole one, also two at once: the same refusal as ea9d616, or the same answers.
4. v0.9.0 and v0.10 open, change and save each other's files.
5. A stop before each row and each entry, which says how far it came. `settle` under a limit on restoring with a small `held_ticks` finishes after a bounded number of calls.
6. Planted: a tally over held rows only, a row left out and taken for nothing, a checkpoint head not checked, a value refused before damage behind it.

## Order of work

1. Measure which part makes up the 103 MB. If it is another one than the log, rows and graphs, this design changes.
2. The tests, and the rows of results.
3. The pass over the log, one function for this and for the bounded save. The author of that one writes it.
4. Checkpoints.
5. `sessions/open.rs` and `session/opened.rs`, only from the commit that Runahead names.

## Decided by the owner on 2026-12-28

1. **About 72 bytes a tick may stay in v0.10.0,** if the measurements confirm the rate and show what comes on top, and the documents name the growth. The qualification at 100,000 ticks stays. Removing it is a priority of v0.10.1.
2. **A damaged result outside the limit may be noticed when it is read.** Results are verified before use, and damaged ones are computed again from trusted evidence. One that was not verified is never returned. The full check stays in `knotrail audit`. Evidence, and checkpoints that cannot be replaced, are excluded.
