# Opening a long session within limits on memory

A working paper for v0.10.0 of 2026-12-28. It is built. For users, [limits on memory](compute.md#limits-on-memory) says what holds. An independent reviewer attacked it by reading, and what they found is in it. It is from reading ea9d616, and says where something was measured. Measured there at 2,000 dense ticks, with limits: opening takes 284 MB of footprint, and training 35 MB. The parts, in live memory: results 129 MB, bytes of the log 35, evidence decoded from them 23, graphs 7.

**The rule:** whatever opening does not hold is lost or filed, by its type. It is never absent. No format changes and no new option.

## What opening reads, in this order, in one read transaction

| | Today | Proposed |
|---|---|---|
| 1. Session row, first and last entry | Read | The same |
| 2. Commit of each tick | All held | The same. 32 bytes a tick |
| 3. Rows of results | Each decoded with its result and held | Each row still checked by its digest, its order and the tally. The result is read and decoded only if the row reaches into the ticks that are kept: the latest `held_ticks`, or as many as the longest delay reads back if that is more. The session row names that delay, also in a file of v0.9.0. For the others only the range is kept. Two ranges are joined if one begins where the other ends, or if a list of what was in doubt fits and names nothing between them. Otherwise what lies between can have been in doubt |
| 4. Log | All bytes held, then all decoded a second time | One pass that checks number, chain and end. An observation goes to the evidence at once, and beyond `held_evidence` only its number and digest stay. All other entries are kept. The codec is called only once the contract is known to be the same, whatever the methods are |
| 5. Checkpoints | All contents held, then all results that count | Each is read and checked alone. Its digest, methods, predecessor and commits stay. **Results are taken from them exactly when opening without limits does so,** which is if a row is missing or graphs are learned again, and only for places that no row covers. A row that was left out covers its places too. They are read one checkpoint at a time, and those within `held_ticks` are kept, counted back from the tick from which the session goes on. If graphs are learned again, that is the tick of the checkpoint |
| 6. Graphs, after the transaction | Every commit read into the store, which lets none go meanwhile | In groups, with `Store::trim` after each |

### Values of checkpoints outside the limit

Such a value has no row and need not be in the table of results, so no cause finds it. It cannot just be let go: computing it from the beginning can exceed `Options::restoring`, and is impossible once its method is gone. So the session keeps the number and the digest of each checkpoint and the ticks that it speaks for, and reads it again when such a place is needed and its cause is not among the results. One checkpoint is in memory at a time.

- **Whether it still counts is asked each time,** also for the one in memory. A receipt can have refuted it since, from this session or from another one of the repository, and then its causes are right and its values wrong. The comparison is that of doubted learning (N1 to N5), in the same transaction. Giving up all results drops these references too.
- **One that was whole at opening can fail later.** If it is damaged or gone, the result is computed again where the evidence allows that. If it cannot be read just then, the call is refused and can be tried again. Neither is ever taken for "there is no result".
- **A change that is under way counts already.** A checkpoint that reaches beyond the first tick that the running call has changed says nothing, although the standings hear of the change only when the call is accepted.
- **A session in doubt, or one that learns again, takes nothing from checkpoints.** Its graphs can differ before any checkpoint is void.
- **The checkpoint that was asked for last stays in memory, under no limit.** It holds the results of its last tick and what a delay can still read, so it grows with the graph and not with the history.

A running session has the same problem today, since it drops these values after its first call.

## What stays in memory

- Results: `Options::held_ticks`. Evidence: `Options::held_evidence`. Graphs: `Store::hold_at_most`. Without these limits all is held, as in v0.9.0, but the log is no longer there twice. In a database in memory nobody can read evidence again, so there all of it stays.
- **Still growing with ticks:** 40 bytes for number and digest, 32 for the commit, and copies of the commits while opening. That is at least 7 MB at 100,000 ticks. A running session has the first two as well. **So memory is not completely bounded, and no document may say that it is,** before this is gone in v0.10.1.
- Still growing with their number: corrections, checkpoint heads, ranges that do not join. One checkpoint and one entry have to fit whole.
- **Measured at `f1430eb2`,** in a release build, with 64 cells, one learned commit at each tick and a save every ten, `held_ticks` 5, `held_evidence` 4,000 bytes and 64 kB of graphs. What opening had at the moment when it had most, in kB, without SQLite's own 5.3 MB, which stay the same:

  | Ticks | Windows of segments | Everything else | The same with a checkpoint every 100 ticks |
  |---|---|---|---|
  | 500 | 173 | 272 | 276 |
  | 2,000 | 524 | 625 | 813 |
  | 4,000 | 1,060 | 1,077 | 1,550 |
  | 6,000 | 423 | 1,300 | 1,885 |
  | 10,000 | 1,379 | 2,326 | 3,460 |

  With and without limits while it was trained, the figures are the same. The last column has 4 cells observed and not 64. **Everything else grows by about 220 bytes a tick, and by 340 with those checkpoints:** the commits and entries of all ticks, several times while opening, and room to grow. That is linear, so opening is not in bounded memory yet. The windows are at most 32 for each segment, 129 kB, and go when segments are joined.
- **Open until it is joined with the limit within a call** (v0.10/limit-in-call): opening that has to learn graphs again, because a commit or a tick row is lost or the methods changed. It comes in where `open_evolution` calls `Evolution::resume`.

## What is checked when

- At opening, as today: the whole log, every tick row, every result row with the tally, every checkpoint by its digest.
- **Later than today:** the content of a result outside `held_ticks`. It is checked when it is looked up by its cause. If it is damaged it is computed again, as today, but `Sessions` counts it then and not at opening. `knotrail audit` finds it at any time. If the list of what was in doubt is gone or damaged, each result that a row names is checked at opening too, and let go of, so that the charge is the same as without a limit.
- **Then a later call can be charged more than without limits.** Without them, opening sees the damage and takes everything that has no result as lost, and what is lost is restored without a charge. With limits it is not known yet. No answer changes, and it takes damage to the file.
- **Checkpoints and evidence are excluded from that,** since they may be impossible to replace. What opening without limits decodes of a checkpoint is decoded here too, also what is then not kept. So a value that cannot be read refuses the opening as `Unmade::Value` in the same cases as today, and in no other.
- Evidence that was filed is compared with the digest in memory when it is read again: `Damaged` or `Unread`, and the call changes nothing. This exists already.
- Which refusal comes first stays the same: damage anywhere in the log, then another contract, then a value that the codec cannot read. So the pass remembers the first such value and goes on to the end.

## Progress, and what is left

The rule of the user: every resumable computation makes measurable progress, finishes, or says why it cannot.

- Opening does not stop and go on. It finishes, or it is refused and nothing has changed. **A refusal by `Budget::stop` has to say how far it came,** as entries or rows of how many. Today `Stopped` says nothing, so a caller whose deadline is always too short cannot tell.
- What opening leaves out is lost, and it says so: from which tick on results are here, and in how many ranges they are not.
- No limit is too small to open with. Evidence and graphs are then read again more often, and as many ticks as the longest delay always stay. What does not fit a limit but has to be there is reported with its size.
- **Settled since:** `settle` promises that each lost tick that it restores stays, so that under `Options::restoring` the next call goes on where this one ended. By reading, `held_ticks` drops old ticks after every call. Then the next call begins with the same ticks again and never finishes. This is so without opening too, but opening makes it common. It begins with a test that fails.

## Where it could go wrong

**Lost or in doubt.** A row that was left out marks exactly its own range as lost. Marking everything would charge other work after a file that was saved without a limit, and **what a call is charged must not depend on a memory limit.** A range that reaches the last tick also has to sort the readers of delays, as `State::lose` does. It must not count as a change either, or the next save writes it anew.

**The charge after the second opening.** `vouch` writes that there are gaps as soon as anything is lost, also if its row is in the file. Then the next opening takes all that has no row as lost, also what was only in doubt, and restores it without a charge. So:

> A gap is a place that is lost, or whose result holds, and that no row in the file speaks for.

So what was let go is one only if it had changed since the last save, or if no row can be relied on. What opening finds lost without a row is one, for example because another session needed the room. A row that opening itself leaves out is none. That is the same for a session that opens and for one that runs.

**A damaged row or a wrong tally** makes the next save remove every row of the session and write those in memory. With a limit the older ones are not there. That costs time and no answer, and these are gaps then.

**The delay in the session row** is written today and nobody reads it. So its first reader needs tests of its own, with an index and with a rebase.

## Prepared for doubted learning

Reading the log, the rows and the checkpoints are separate calls, since a Doubtful session takes no saved result. What picks the checkpoints that count takes the lowest entry that may count, 0 for now.

## Files of v0.9.0

They need nothing. The tables, digests and sums are the same, and nothing is written at opening.

## Tests that would refute it, written first

1. Peak of live memory at opening with 2,000 and 10,000 ticks and the same limits, dense and sparse, with and without checkpoints. It may differ by a stated number of bytes a tick. This has to fail on ea9d616.
2. Twins over random histories with delays, corrections, checkpoints and restarts, one opened with limits and one without: same answers, causes, provenances, commits, logical work and log. Among them a delay that an edit made shorter. Files saved with and without a limit.
3. Every kind of row deleted, changed, exchanged or put back to an older whole one, also two at once: the same refusal as ea9d616, or the same answers.
4. v0.9.0 and v0.10 open, change and save each other's files.
5. The charge after a second opening, with a save in between and something in doubt. An old damaged result, and that only the charge differs. Rows gone and checkpoints whole, with a small `held_ticks` and a limit on restoring. Reads that fail once during opening.
6. The first tick after opening costs at most twice the second, at two lengths and with a file in which no deep correction has dropped the results. On ea9d616 it costs 75 times as much, nearly all of it for dropping what opening had just loaded.
7. A stop before each row and each entry, which says how far it came. `settle` under a limit on restoring with a small `held_ticks` finishes after a bounded number of calls.
8. Planted: a tally over held rows only, a row left out and taken for nothing, a checkpoint head not checked, a value refused before damage behind it.

## Order of work

1. Measure which part makes up the 103 MB. If it is another one than the log, rows and graphs, this design changes.
2. The tests, and the rows of results.
3. The pass over the log, one function for this and for the bounded save. The author of that one writes it.
4. Checkpoints.
5. `sessions/open.rs` and `session/opened.rs`, only from the commit that Runahead names.

## Decided by the owner on 2026-12-28

1. *Measured since: 128 to 165 bytes a tick stay after opening, and at the peak while it opens it is about 220, without the windows of segments. So the 72 were not confirmed, and the documents for users give the measured figures.* **About 72 bytes a tick may stay in v0.10.0,** if the measurements confirm the rate and show what comes on top, and the documents name the growth. The qualification at 100,000 ticks stays. Removing it is a priority of v0.10.1.
2. **A damaged result outside the limit may be noticed when it is read.** Results are verified before use, and damaged ones are computed again from trusted evidence. One that was not verified is never returned. The full check stays in `knotrail audit`. Evidence, and checkpoints that cannot be replaced, are excluded.
