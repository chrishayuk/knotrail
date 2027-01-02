# What the v0.9 format has to achieve

Conditions for the saved format of v0.9, written by the independent reviewer on 2026-12-27 **before reading any text of its specification**, so that the design cannot shape its own test. The baseline is the tag v0.8.0. The first part is as it was sent. [What was changed](#changes-agreed-before-the-baseline) at the designer's request, before any baseline was measured, follows it and takes precedence.

Sizes: N = 1, 10 and 100 million occurrences in one graph with one saved tick of results; and a learner of 2,000 occurrences with T = 200, 2,000 and 20,000 ticks. Every condition is a count that the same program prints on both versions: bytes read and written by the process (not pages mapped), instructions retired, peak memory owned by the process, operations examined and run, statements or records read. Times are reported and decide nothing.

## Cost

C1. **Opening** (the repository at a head, and resuming one saved session, nothing asked): bytes read, instructions and owned memory at N = 100 million are at most 2 times those at N = 1 million, and at T = 20,000 at most 2 times those at T = 200. Opening reads no record of an occurrence and no result.
C2. **First demand** of 1, 100 and 10,000 occurrences at the last tick, whose results are saved: bytes read and instructions follow the number asked and the depth of the index, not N. At N = 100 million at most 2 times N = 1 million. No operation runs.
C3. **First demand of something that must be computed** (results of a cone of 1,000 occurrences absent): operations run = the cone; bytes read at most 2 times from N = 1 million to 100 million.
C4. **First tick after a restart** that changes 10 inputs, **in a session that computes on demand**: examined, run, uses looked at and bytes read within 2 times those of the 100th tick of the same process. Nothing is "in doubt once" merely because the process is new: what was settled when it was saved is settled when it is opened, and a value read right after opening, before anything is settled, is the one that the session that never stopped reads, or is told as dropped. An eager session examines every occurrence at every tick, in v0.8.0 as in v0.9, so the first tick and the hundredth are within 2 times of each other while both cost the graph: for an eager session the report states only that, and its first tick after a restart runs no more than what the build left to run.
C5. **First save after a restart** with r new results: bytes written at most a fixed amount plus 2 times the size of the r results, the same at T = 200 and T = 20,000, and no read or statement for each result that was read back.
C6. **Opening plus first useful result**, the sum of C1 and C2: work may not move from one into the other. Both are reported and the sum is what is compared with v0.8.0.
C7. **Owned memory** after C1 to C5 at N = 100 million: within 2 times N = 1 million. Mapped pages are reported apart.
C8. **Size on disk** of the same content: at most 1.25 times v0.8.0, indexes included.
C9. **What v0.8.0 already does must stay:** an incremental save writes what is new; a change to the past costs the ticks that follow; a tick on demand does not cost the graph.

## Damage that has to be noticed

For each: by open, or by audit and by the first read that touches the place. Never a value returned from a damaged place, and never a write on top of it.

D1. A file cut at any byte. At open if a header, an index root or the list of files is touched; otherwise at the read that reaches it.
D2. One flipped bit anywhere. In a header, the list of files or an index page on the path of a read: at that read. In a record or a result: at the read of it. Audit finds all.
D3. An index entry that points at a whole and valid record of something else (another occurrence, tick or cause): at that read, because the record names what it is.
D4. A pack or file that is absent, of another repository, of another version of this repository (an older copy put back), or exchanged for one of the same length: at open, by identity, length and digest in the list of files.
D5. A saved session of another graph or another repository, and a head that is ahead of or behind the saved session: reported as that, at open of the session.
D6. A write that was interrupted at any point (the power loss model): opens as wholly before or wholly after, or is refused as unfinished with what to do. Never a mixture and never silently less history.
D7. A backup or copy that is not complete: refused as unfinished.
D8. A file of the format of v0.8 or older: refused with the version it has and the tool that converts it. A file that declares a feature this build does not know: refused naming the feature. A newer version: refused naming it.
D9. An empty or new file where history is expected (packs or sessions beside it): refused as lost.
D10. Counts: a head says how many commits, occurrences and results it stands for; fewer found is an error of audit.

## Equivalence

E1. Every value, cause, provenance and graph of every tick equal to v0.8.0 on the same random histories and evolutions, after every step, also across save, death and resume.
E2. A file of v0.8.0 converted once: the same heads, the same answers, counts and digests printed by the tool, and the old file not changed.
E3. A reader written from the specification alone, by somebody who did not write the format, opens a small file, checks it and reads one head and one result.
E4. What open verifies and what only audit verifies is written down, and a test for each line of D shows which.

## Changes agreed before the baseline

The designer accepted every condition and factor above except these, on the same day, before the baseline existed and before the reviewer had seen the specification. Each is accepted as written here, except C5, which is open.

- **E1.** A cause gets a version as its first field in v0.9, so no cause can equal that of v0.8.0. Values, statuses and graphs are compared for equality. Causes and provenances are compared by which places share one: two places have the same cause in v0.9 exactly when they had in v0.8.0.
- **D4.** At open, a file is checked by presence, identity and length. Its content is checked at the first read of each object, and all of it by audit: a digest of everything at open would break C1. Two cases cannot be noticed from inside and are not asked for: an older copy of the whole repository put back, which is a complete earlier state, and an older database beside newer packs, which is what an interrupted publication leaves. For the second, the newer packs must be reported as not referenced and never removed by the engine on its own. The reverse, a database that names a pack which is absent or shorter, is noticed at open.
- **D1.** A write-ahead log that is cut gives the transactions before the cut, a whole earlier state. That passes. For the database and the packs D1 stands.
- **D2.** A flipped bit is noticed, or has no effect on any answer. A free page or unused bytes may pass.
- **C5. Decided by the owner on the evening of 27 December 2026:** no fixed number of bytes for every result. What a result takes is measured and reported, with values, identities and provenance apart. The consumer sets a limit, results that can be made again are dropped safely, and growth stays bounded on representative work, for which C11 holds. That nothing is read or stated again for a result that was read back stays as C5 has it. What follows was written before. **Not agreed at that time.** Where a result holds has to be written too, so 2 times the size of the results cannot hold for small values. The designer proposes a fixed amount, plus 2 times the bytes of the new values, plus 400 bytes for each new result. The reviewer proposed 400 bytes or what v0.8.0 writes for each new result in the baseline, whichever is smaller, and had read the design before the designer answered, so does not change that wording now. By the estimate in the specification the design meets the first and misses the second by about five times. The owner decides. Either way content is what counts, the bytes written to the file are reported beside it, and the ratio to v0.8.0 is printed as its own line. **Both versions count the same things: the content of every row that a save writes.** `Archive::written` of v0.8.0 counts encoded ticks and values only and leaves out the cause, identity and digest stored beside each result, so it is reported but is not the figure that is compared. The owner decides on the allowance when both figures are measured.
- **C8.** Stays at 1.25. If a session in which everything is settled and values are small misses it, that is a miss and is reported as one.

## Added at the owner's request, after the first draft was read

These were written on 2026-12-27 after the reviewer had read the first draft of the specification and its second commit (`7f94a03`), so they do not have the standing of the conditions above. The owner asked for the first change to the past as its own moment, for growth up to a million ticks, and for five areas to be challenged. The factors are the reviewer's.

C10. **The first change to the past after a restart**, reported apart from opening, the first demand and the first save. (a) At the last tick: bytes read and written, instructions and operations within 2 times from N = 1 million to 100 million and from T = 200 to 20,000. (b) At tick T/2: at most 2 times the physical reads of v0.8.0 for the same change, bytes written at most 2 times those of the same change made at the last tick plus what the ticks that follow need, and a straight line in the ticks that follow.
C11. **Growth for each tick, up to a million ticks**, for the learner. With old rows dropped, old entries sealed and checkpoints at the distance the specification recommends, all of them counted: the bytes of all files added for each tick are at most 2 times those of v0.8.0 on the same history, and the growth for each tick over the last tenth of the run is at most 1.1 times that over the second tenth. Without any of the three: reported, and a straight line. If v0.8.0 cannot be run to a million ticks in reasonable time, the baseline says how far it went.
C12. **Made again from the log.** With every derived table deleted, opening and settling gives the same statuses, values, causes, provenances and commits as the session that was never cut, on random histories and evolutions with changes to the past, late observations and checkpoints. Its cost after a checkpoint is at most 2 times a cold run from that checkpoint, and does not depend on the ticks before it.
C13. **An old tick whose rows were dropped** is answered at the cost of the ticks since the checkpoint before it, not of the history.
D11. **A value that is whole and wrong** (planted into the cache with a right digest, at a place that a checkpoint covers and at a place upstream of one) is never taken into a checkpoint. The checkpoint is refused and names the place.
D12. **After a cut,** anything that would read before it (a delayed use that a later graph adds, a reinstated observation, a change to a tick before it, a question about it) is refused by that name. It is never answered as if it were before the start of the session.
D13. **A lost row in any derived table** gives doubt or a refusal, and never an older graph, a missing observation or an older answer. A test removes single rows from each table.
E5. **Another contract** at opening is refused and names both. "Compute again" equals a cold run of the new code over the log. "Go on from here" leaves every earlier value bit for bit as it was and read-only, and says in the log where the contract changed.
E6. **Equal continuation.** A session continued from a checkpoint agrees with the one that never stopped in every answer and every refusal, after every call of random histories. It may refuse where the other answers only because evidence was cut on purpose, because the contract is another one, because damage was detected, or because the work of making lost state again went over a bound of its own. Each has an error of its own, and the test counts each apart.
D14. **Verification beside a running session.** While another process verifies a checkpoint, the session learns, corrects a tick before the checkpoint, corrects and takes the correction back, is killed before and after it admits the receipt, compacts, seals and cuts. A receipt is admitted only for a checkpoint that was never made void, a void checkpoint stays void, two receipts with different verdicts are refused and reported, and no run ends with a checkpoint that has authority and differs from a cold run.
