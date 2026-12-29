# Doubted learning

The design of v0.10, reviewed on 2026-12-28 and built. Each point has a number, so that a test can name it. For users, [what to do when a result was found to be wrong](compute.md#when-a-result-was-found-to-be-wrong) says it in short.

## What it is for

A receipt can show that a saved result was wrong although its cause was right, for example because an operation was broken. v0.9.0 then gives up every saved result. An evolution also built graphs from such results, and nothing keeps in mind that these may be wrong too. Computing again does not help: the wrong graphs give the same results again.

**The rule:** knowledge that something has to be learned again is never lost. Work that was only begun may be.

What was decided: the doubt survives every restart. Learning again keeps to the budgets. A part of it never counts as valid. The original history stays readable. A completed one lets checkpoints be verified again. Progress over a restart can wait for a later v0.10. Observations that the right graph has no place for need an explicit new session, and learning that depends on doubted learning is reported and not repaired. Where it is uncertain, that costs performance before it costs correctness.

## The states

| State | When | What is possible |
|---|---|---|
| Current | No refutation is known in the repository | Everything |
| Doubtful | There is one, and nothing vouches for this session | Reading, explaining, saving what was accepted before, learning again |
| Relearning | Learning again has begun and is not complete | The same. Nothing of it can be read as valid |
| Recovered | It learned again after the last refutation | Everything. It says when it recovered and why |

D1. A Doubtful evolution refuses observations, corrections, a rebase and trials by a name of their own. It can still make and verify a checkpoint and admit a receipt, since a second refutation has to be recorded too.

D2. **Recovered means learned again, and not proven right.** If the operation is still broken, the graphs are wrong again and nothing can tell. So the report recommends a checkpoint that another process verifies.

D3. Whatever is explained while Doubtful is computed now and may never have been there. It is labelled so.

## The evidence

E1. The refutations are the receipts in the logs. **F** is a digest over the digest of the first entry, the number of refuting receipts and the number and digest of the last of them, of each session that has one. The last one covers all before it. The number alone is not enough: two copies of a file can go on apart and refute the same session once each, for other reasons.

E2. The repository keeps a list of them that never lets go of one. F is taken over this list and the logs together, with one entry for the last receipt of each log. The rows of the sessions say only how many. So that receipt is looked for in the log, from its end, if the list does not have as many, or names one that the log does not have at that number. **An entry of the list that is not in the log stays beside the one that is.** The log can be from an older copy, and with one entry for both a new refutation could go unnoticed. If the list is lost or damaged, F comes from the logs. They have every refutation, because nothing takes an entry out of a log: learning again adds to it. So the list only makes this quick. Whatever deletes a whole session one day has to write the list first. If the list is lost, no log names a refutation and a session still has a row, F is not known, since such a row is only written after one. **A whole row that holds only an origin (L6a) does not count for that,** since it is written without one too: a corrected evolution can be saved in a copy of the file from before the refutation, where nothing is refuted. So if the list is lost, no log has the refutation and such a row is all that is left, nobody knows of it any more, as if that row were not there. In one file that needs a log from an older copy beside a list that was ahead of it. A damaged row counts, since nobody knows what it was.

E3. If the row of any session cannot be read, F is unknown. That means Doubtful, and never that there is none.

E4. An evolution that comes out with another commit is a refutation. `verify_evolution` returns a receipt with `Finding::OtherCommit`, which v0.9.0 can read, in place of an error. A receipt names a checkpoint, so an evolution that has none has to save one first, and the documents say so.

E5. Commits are compared from the last entry of recovery on. A `Rebase` from tick 0 that v0.9.0 wrote counts as one here. Otherwise the old entries of an evolution that was cured would refute it again. A refuting receipt that v0.9.0 still writes for a checkpoint from before the recovery does count, and costs learning again. That cannot repeat without end, since a log takes a receipt only if it says something new, and a checkpoint is refuted once.

E6. A receipt that was admitted and not saved yet makes its session Doubtful at once.

E7. **Only that there is a finding has an effect, not the place it names.** Every result is given up and all shared ones are dropped, whatever tick and occurrence the receipt names, and learning again begins at tick 0. So nothing before that place stays trusted because of it. The place can depend on `held_ticks`: verifying takes results from before its start out of the checkpoint there, and with a limit it makes some of them again. If that checkpoint is wrong itself, the two ways can name different places, and the one with a limit can find a difference where the other one finds none. A confirmation says no more than that a checkpoint follows from the one that it names in `from`. [This test](../tests/finding_place.rs) compares both and learns again after each finding.

## The table

T1. It is optional. v0.9.0 leaves it alone: tried for opening, saving, publishing, compaction, backup and recovery.

T2. A session has one row, under the digest of its first entry: number and digest of the entry where it recovered, number and digest of the last entry that it speaks for, F, its own row in `knotrail_derived`, the old tip, and a digest.

T3. It counts only if both entries are in the log, the last one is the last of the log, and F is the F of now. For an evolution the entry of recovery is a `Rebase` from tick 0 or the first entry. **Lost, damaged or out of date, it costs learning again and never gives trust.**

T4. If only the row in `knotrail_derived` differs, the session gives up its placed results and stays as it is. So it does if the tally of the results is not the one of the last save that knew of the refutations (N4): v0.9.0 replaces a result in its place, and the placed rows of others that name it do not change. **A save that drops rows of another session for want of room names the new row of `knotrail_derived` in the row of that session,** if and only if the old one was named there and the tally was right until then, in the same transaction. So a limit changes no charge. Nothing else in that row changes, and one that did not count before does not count after it. Rows that are dropped for another reason, such as a contradicted result, and whatever v0.9.0 drops, are not carried along.

T5. The repository has one row: the list of E2, F, the sum over the list of sessions, and the tally of the results. v0.9.0 changes both sums with whatever it writes. So a save reads one row to see whether F has to be found anew. A sum or tally that is missing or damaged counts as a different one. **Whoever writes a new one has compared the old one in the same transaction.**

T6. Digests are against accidents and not against forgery, as in the whole file. The independent proof is `verify_evolution`.

## Noticing

N1. F is compared at opening, at each save, and in each transaction that looks something up, before anything is read there. The result comes from that same transaction.

N2. What can skip this is `PRAGMA data_version`, read inside the transaction, together with a counter in `Repository` that goes up with each of its own writes. The pragma does not show writes of the same connection. After a reconnect it counts as changed.

N3. If F changed, the session is Doubtful from then on and says so.

N4. If F is the same and the tally of the results is not, somebody wrote who does not know this. Then the lookup finds nothing and the session computes. It stays Current, since everything that it took before was compared. It vouches for no shared result. Opening asks the same (T4). **The tally speaks for the results only if the list beside it gives the F of now.** The same results can come back after a refutation, for example from a checkpoint that v0.9.0 still takes, and then they are the wrong ones again. A tally that is missing on either side, or a list that was made again from the logs, speaks for nothing.

N5. After a refutation all results are compared with their tally, which takes longer the more there are. A save leaves that out if the one before it through the same `Repository` compared them or wrote them itself, and nobody else has written since: `PRAGMA data_version` is the same, the tally is the same, and the pages show that nothing was written over. After a save the lookups take over what it left, if nobody has written until they see a fixed state. **Whatever is not certain costs a comparison:** the first save after opening, one after a write of somebody else, one after a save that failed, and one that does not know the pages of the file.

N6. A session that neither saves nor looks anything up is not told. The documents say so. They also say that after a refutation every process should move to v0.10.2: beside v0.9.0 it is safe and shares nothing, and v0.10.0 and v0.10.1 can share what is in doubt (R1).

## Results and checkpoints

R1. A Doubtful session shares no result. **The save decides that from what it finds itself, before it shares anything,** and not from what the session knew before. An evolution shares only if nothing was refuted or this save finds that something vouches for it. If the refutations are not known, nobody shares. v0.10.0 and v0.10.1 asked the session, which hears of the doubt only after the save, so its first save shared.

R2. While there is a refutation, a checkpoint counts only if its entry is after the entry of recovery. This is decided before the first value is shown.

R3. Shared results are dropped by learning again if the tally differs, or by a call of the user. Otherwise each session that learns again would take away what the recovered ones shared. A lookup that finds another tally drops nothing.

R4. **Two signs tell that an older version shared results of a Doubtful one.** If there is a refutation and the `turn` of the shared results is 0, v0.10.0 or v0.10.1 dropped them last, since this version leaves another number. The other sign is a Doubtful evolution that has placed rows, since the refutation dropped them and it gets none here. In both cases, and if the tally is not the one of N4 because v0.9.0 wrote since or it is damaged, nobody uses the results and nobody adds to them. They can be the only copy there is, if their operation is gone. **So a save into such a file is refused as `Failed::Suspect` before it writes anything,** and only `Sessions::forget_results` ends that. The save, the lookups and `Repository::has_suspect_results` ask the same function. It goes over the results and the sessions if somebody else can have written, and over neither after a save of its own. If F cannot be known and there are results, it is refused too. If F is empty, never. **Neither sees everything that v0.10.0 or v0.10.1 shares in a file whose results this version dropped.** The number is not 0 there, and the count is right. If the Doubtful evolution is saved there a second time, or learns again there, it loses its own placed rows and the results stay. Then nothing in the file says from whom they are, they are used, and another evolution can learn wrong graphs from them. Only moving every process prevents that.

R5. A refutation names a tick and a place or a commit, and no cause, operation or version. It is the first difference, and what caused it can lie further up. So the results of the operation that was wrong cannot be held back, neither for an evolution that was begun after the refutation nor for a session without learning.

## Sessions without learning

S1. They have nothing to learn again. When one notices a refutation it gives up what it holds, in memory and in its placed rows, and computes from its evidence. Its row then names the last entry that it had when it did. One that finds out by its own save gets its row with the next one. One that was made again from a checkpoint of its log counts as if it had just found out, since it holds what the checkpoint says. A log that is read from the repository says the same of its checkpoints, as `Standing::is_doubted`. One that is kept elsewhere cannot say it.

S2. An evolution that v0.10 begins after a refutation is Recovered from its first entry on. If F changes before its first save, it gets no row, apart from what L6a keeps.

S3. One that v0.9.0 began after a refutation is Doubtful in v0.10, since nobody says what it took over.

## Learning again

L1. The old results go first, so there is one working set and not two.

L2. Every tick is derived anew from the evidence, from 0 on, on the base of now. It never stops where a graph equals the recorded one. It uses no shared result and no earlier checkpoint.

L3. It keeps to the limits of the caller. If operations run out, it says how many ticks of how many are done, and the next call goes on. If not even one tick fits, it is refused with the size that it needs at least, by the measure that was too small: the size of a pass or a budget. What an operation needs is only known once it is asked, so with that size it comes further, and it can turn out to need more. To begin needs a look at every use, and that number is exact.

L4. It takes corrections that apply before it begins, and only those. A correction can name an occurrence that only the wrong graph had, and that would otherwise be refused for good. What was learned before the tick of a correction stays.

L5. It reports every observation and correction found that the right graph has no place for, each with its tick, its occurrence and the reason. It says up to which tick it looked. They can be read and exported.

L6. An observation of such an occurrence cannot be taken back in the log, and v0.10.0 adds no kind of entry for that. The same holds for a correction that nothing withdraws. The session stays Doubtful and readable with all its evidence. **The way out is an explicit call that begins a corrected evolution under another name,** from the evidence of the old one without the observations that the caller names. Nothing is left out that was not named. The call returns what was left out, so that the caller can keep it: the corrected session alone does not show it.

L6a. The optional row of the corrected one names where it came from: the digest of the first entry and the last entry of the old one, and what was left out. This is judged by the first entry and a digest of its own and not by T3, and it is carried on whenever the row is written again. The entries have no place for it. So that the relationship does not hang on that row alone, the first save also makes a branch at the base of the corrected one, with the digest of the first entry of both in its name. v0.9.0 keeps that too. What was left out is known only from the row, or by comparing the two logs. [Bytes of a saved session](session-format.md#where-a-corrected-evolution-comes-from) has the layout of the row.

If F changes before the first save, nothing vouches for the corrected one. Its row then holds only where it comes from, behind a mark that says so in place of the entry of recovery. **That mark is no F, so it can never match one,** and the session is saved Doubtful and learns again like any other. Such a row is no trace of a refutation (E2). A recovery that has to make the table again takes over each origin that it can still read there and whose own digest is right. It takes no trust from there. For the others the branch remains, and nobody claims to know what was left out.

L6b. The corrected one is told each tick and then its corrections, as a caller would. So an edit can be refused that a later correction of that tick prevents. Then nothing begins, and the call says what the graph refused. Learning again in the old one does not have this, since it knows the corrections before.

L7. Completion is one transaction: the corrections, a `Rebase` onto the base of now, the ticks, a branch at the old tip, and the row of T2. In that transaction F and the last entry are compared with those at the beginning. If one differs, nothing is written. If only the tally of the results differs, it took no shared result, and is refused by R4 until they are dropped. What it learned waits in memory, and completes with the next save.

L8. A stop before that leaves the session Doubtful, with its old history.

L9. The branch has the digest of the first entry and the number of the entry in its name. It keeps the last learned version through a compaction, also one by v0.9.0: tried, 8 of 8 graphs. It does not keep what earlier corrections replaced, and a user can delete it. So the row of T2 names the old tip as well.

L10. The graphs of a tick before and after can both be asked for, with the refutations that caused it.

L11. There is no short cut for a session that took nothing from others. Its own process may have run the same broken operation. So unrelated runs belong in repositories of their own.

L12. **Forgetting is no refutation.** `Sessions::forget_results` drops results and puts nothing in doubt, since it does not know whether one was wrong. An evolution that learned from one keeps its graphs. Only a receipt with a finding makes it doubtful, and that needs a checkpoint made after the wrong result was taken. [The steps](compute.md#if-you-do-not-trust-the-saved-results) make one. Open for later: whether a refutation should reach by itself all that was learned from the result, with the history kept.

## Bases

B1. A session can begin on a graph that another evolution learned wrongly. While there is a refutation, opening, a call of the public API and `knotrail audit` look in the history of the base, within a limit, for a commit that a Doubtful evolution learned, or one that a Recovered evolution replaced: behind the branch of L9 or the old tip in its row. What v0.9.0 replaced is not known. They report the graph, the session that it came from and the refutation. **They only report.** No published graph is repaired, voided or written anew, and the session that is warned is not refused anything. Every new base is looked at: at opening, at a rebase, and when a session without learning moves to another commit.

B2. This is about the base. Whether the session learned wrongly itself is what the states say, and only that is refused anything. There are four answers, each by its own name:

| Answer | What follows |
|---|---|
| The base is confirmed to be wrong: a recovered evolution replaced it | A warning, stronger than the next one. Learning again on the same base does not help, so recovery needs a base that the user names |
| Potentially affected, through dependencies that are known | A warning with the reason. It is a possibility and not a finding |
| No known issue | It goes on |
| Not known, because the limit was reached or something could not be read | It says so, and never that there is no known issue |

B3. A graph that somebody built anew by hand from doubted values is not found. The documents say so.

B4. While nothing is refuted, opening and running cost what they did before. This is to be measured.

## Limits

- An older copy of the file does not know of a refutation that came later.
- **A log can lack a refutation that the list has,** if it is from an older copy than the list. Then only the list names it. If the row of the list is lost as well and rows of sessions are still there, F is not known (E2), and learning again is refused as `Failed::Refuted` each time, since no save can say after which refutations it came. That is safe and does not end by itself. `Sessions::begin_evolution` is refused for the same reason, so a new name in the same file is no way out. A new repository is, with an evolution that is told the observations and corrections of the log.
- **If the whole table is lost in that state, nothing in the file names the refutation any more,** and nobody is in doubt because of it. A log that has the refutation does not need the table.
- After a refutation the old values are gone from the file. Only the graphs of the old history stay, and the evidence.
- **An evolution in doubt that also lost a row of `knotrail_tick` cannot be opened by the repaired operations,** so L1 to L11 do not reach it. Opening has to derive the graphs again, and they are not the saved ones: `Unmade::OtherCommit` or `Refusal::Stranded`. `Sessions::begin_corrected` (L6) is the way out, also with nothing to leave out, since it needs only the log.

## Still to be tried

- An edit that the right graph refuses while learning again.
- What reading F from all session rows costs with many sessions.
- Two processes that complete at the same time.
- Tried since, in `tests/foreign_evolutions.rs`: v0.9.0 saves into a file after a completion, and v0.10 opens it again.
