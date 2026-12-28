# Opening in bounded memory

A design for v0.10.0 of 2026-12-28, not reviewed and not built. It is from reading ea9d616. Nothing here is measured, except the two figures that Runahead measured at 2,000 dense ticks: opening takes 103 MB, training 30.5 MB.

**The rule:** whatever opening does not hold is lost or filed, by its type. It is never absent. No format changes and no new option.

## What opening reads, in this order, in one read transaction

| | Today | Proposed |
|---|---|---|
| 1. Session row, first and last entry | Read | The same |
| 2. Commit of each tick | All held | The same. 32 bytes a tick |
| 3. Rows of results | Each decoded with its result and held | Each row still checked by its digest, its order and the tally. The result is read and decoded only if the row reaches into the last `held_ticks`. For the others only the range is kept, and joined with its neighbour |
| 4. Log | All bytes held, then all decoded a second time | One pass that checks number, chain and end. An observation goes to the evidence at once, and beyond `held_evidence` only its number and digest stay. All other entries are kept |
| 5. Checkpoints | All contents held, then all results that count | Each is read and checked alone. Its digest, methods, predecessor and commits stay. Results are read again one checkpoint at a time, and only those within `held_ticks` are kept |
| 6. Graphs, after the transaction | Every commit read into the store, which lets none go meanwhile | In groups, with `Store::trim` after each |

## What stays in memory

- Results: `Options::held_ticks`. Evidence: `Options::held_evidence`. Graphs: `Store::hold_at_most`. Without these limits all is held, as in v0.9.0, but the log is no longer there twice.
- **Still growing with ticks:** 40 bytes for number and digest, 32 for the commit, and copies of the commits while opening. That is at least 7 MB at 100,000 ticks. A running session has the first two as well.
- Still growing with their number: corrections, checkpoint heads, ranges that do not join. One checkpoint and one entry have to fit whole.
- **Not bounded:** opening that has to learn graphs again, because a commit or a tick row is lost or the methods changed. That needs the limit within a call.

## What is checked when

- At opening, as today: the whole log, every tick row, every result row with the tally, every checkpoint by its digest.
- **Later than today:** the content of a result outside `held_ticks`. It is checked when it is looked up by its cause. If it is damaged it is computed again, as today, but `Sessions` counts it then and not at opening. `knotrail audit` finds it at any time.
- Evidence that was filed is compared with the digest in memory when it is read again: `Damaged` or `Unread`, and the call changes nothing. This exists already.
- Which refusal comes first stays the same: damage anywhere in the log, then another contract, then a value that the codec cannot read. So the pass remembers the first such value and goes on to the end.

## Two places where it could go wrong

1. **Lost or in doubt.** A row that was left out marks exactly its own range as lost. Marking everything would charge other work after a file that was saved without a limit. It must not count as a change either, or the next save writes it anew.
2. **Delays.** A running session keeps more than `held_ticks` if an edge reads further back. How far is known only once the graph is open, after the rows were read. Then the missing rows are read in a second transaction, and only if the session row and the tally are still the same. If not, they stay lost.

## Files of v0.9.0

They need nothing. The tables, digests and sums are the same, and nothing is written at opening.

## Tests that would refute it, written first

1. Peak of live memory at opening with 2,000 and 10,000 ticks and the same limits, dense and sparse, with and without checkpoints. It may differ by a stated number of bytes a tick. This has to fail on ea9d616.
2. Twins over random histories with delays, corrections, checkpoints and restarts, one opened with limits and one without: same answers, causes, provenances, commits, logical work and log. Files saved with and without a limit.
3. Every kind of row deleted, changed, exchanged or put back to an older whole one, also two at once: the same refusal as ea9d616, or the same answers.
4. v0.9.0 and v0.10 open, change and save each other's files.
5. Another process saves between the two transactions. A stop before each row.
6. Planted: a tally over held rows only, a row left out and taken for nothing, a checkpoint head not checked, a value refused before damage behind it.

## Order of work

1. Measure which part makes up the 103 MB. If it is another one than the log, rows and graphs, this design changes.
2. The pass over the log as one function that begins at a given number and digest. `whole` is built on it, and the bounded save could use the same one.
3. Rows and checkpoints. 4. `sessions/open.rs` and `session/opened.rs`, only from the commit that Runahead names.

## Questions for the owner

1. **May about 72 bytes a tick stay in v0.10.0?** Recommended: yes, stated in the documents. It is 7 MB at 100,000 ticks and 72 MB at a million, so the goal of 1.1 times at a million needs digests in blocks, in v0.10.1.
2. **May a damaged result outside the limit be noticed when it is read, and not at opening?** Recommended: yes. It never gives a wrong answer. Checking it at opening costs time and no memory, so the other choice is possible.
3. **May opening that learns graphs again stay unbounded until there is a limit within a call?** Recommended: yes, if the documents say so.
