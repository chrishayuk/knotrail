# Qualification by consumers

Tests in this repository show that Knotrail does what it says. They do not show that it is what a program needs. Before v0.10, two programs with different purposes have to do their own normal work on one engine, through its documented public API: QLM and the second program below. A third was planned and is put off.

**Nothing here has been done yet.** By [the rule of the acceptance register](acceptance.md), a capability counts only once a program really uses it. An experiment, a demonstration or a test suite that calls Knotrail does not count.

| Program | The work | What it needs most |
|---|---|---|
| QLM, language computation | Predict one token after another, correct an earlier one, save, stop, go on | Small changes to a large graph |
| The second program | Try many small changes of which few are kept, keep what was learned, go on after a stop | Very cheap repeated runs, and one place for its lasting state |
| The third program, **put off** | Change its own graph while it runs, return to a checkpoint, go on | A graph that changes itself and lasts |

Only what the second and third need from Knotrail is described here.

**What putting off the third leaves open:** a graph that changes itself while it runs is tested in this repository and in experiments. No program needs it for its own work yet. It stays on the [roadmap](../roadmap.md) and counts as unproven until one does.

**What is not asked:** that a program learns well. Whether the engine is correct and whether a program learns are two questions, and only the first holds up a release of Knotrail.

## Where each stands

On 27 December 2026.

- **QLM** keeps its graph in structures of Knotrail but opens no session. A shape for its prediction was measured with synthetic programs only. Its team makes the real one.
- **The second program** has begun, by the report of its team. No cost has been measured and nobody else has checked it, so it does not count yet.
- **The third program** is put off since 27 December 2026. v0.9 does not wait for it.

## What each has to show

1. **The same behaviour.** The program runs its existing implementation and the one on Knotrail on the same inputs, chosen before the run. Results are equal bit for bit, or differ within a bound that the program declared before. Refusals and limits are compared too.
2. **It goes on.** Stopped in another process at any step and opened again, it gives what a run without a stop gives, for later corrections and learning as well.
3. **One authority.** No second place holds the state, computes the result or saves it. The old implementation can serve as the reference of the comparison. It is not a fallback in normal work, and there is a plan to delete it.
4. **Public API only.** No private access, no changed copy of Knotrail, no direct change to its tables.
5. **The cost is known**, better or worse, against the existing implementation on the same machine and work:

| Measure | How |
|---|---|
| Time | For each step, the median and the slowest of a hundred, and the whole run |
| Instructions | Where the system counts them, since time varies on a busy machine |
| Memory | The peak, and what stays after the work |
| Storage | Bytes for each step, and after the whole run |
| Growth | The same at two lengths or sizes, at least ten times apart |
| Code | Lines of production code removed, and added, adapters included |

A program that is slower on Knotrail can still pass 1 to 4. The report says how much slower and why, and the program decides whether it adopts it.

## What is particular to each

- **QLM:** a correction of an early token, compared with a graph made from nothing. A refusal at a limit, after which the session is as before. A generation in which the store does not keep every step in between. As its team answered:
  - *Bound:* none. Equal bits everywhere, with the same refusals at the same points and the same charges. Its two fixed panels of 200 and 800 requests are among the inputs.
  - *Work:* first the read that finds what can be used again, then the read of clauses. Both do work in proportion to the document today. At 250 and 2,500 tokens, and 10,000 as a further figure.
  - *What goes:* first, the walks of that one read from every candidate and its share of the replay after a correction. The replay as a whole, and the matching of old IDs to new ones, can go only when every read is computed this way. The first qualification does not promise that.
  - *Baseline:* the present implementation after its team has removed work that is not needed, so that the comparison is with the best that exists.
  - *Saving:* what Knotrail saves is a cache beside QLM's own record, compared with a rebuild when it is opened. So this shows that a session goes on correctly. It does not show Knotrail as the place where the record is kept, and the time to open includes the rebuild for as long as that is made each time. Opening is reported with the rebuild and without it. The rebuild stays until three things are there: this qualification has passed on the released version that QLM uses, with a stop at every step; the saved session carries the digests of QLM's recipe and of the part of its log that it was made from, and is refused if they do not fit; and many random reopenings on QLM's own work show no difference. Then a digest and a sample can take its place, which the owner decides.
  - *Checked by* its Guardian, who writes neither side.
- **The second program:** two parts, reported apart. One does not wait for the other, and a failure on cost in the second part is evidence for v0.10 and does not hold v0.9.
  - *Lasting state.* Knotrail is the one authority for which revision holds, for the trials and their verdicts, and for going on after a stop.
  - *Many trials.* Changes that are tried and taken back, and then one that is kept, equal bit for bit to the program's own implementation. While that one stays in use, point 3 is not met for this part.
- **The third program,** if it is taken up again, or another one that needs this: a change that is made inside the graph while it runs, a checkpoint directly before and after that, and later changes that equal a run without a checkpoint. A change taken back.

## What was missing

Found by programs in their own work, for after v0.9:

- Publishing a commit to a new branch takes two calls, `branch` and `publish`. A stop between them leaves a branch at the old commit, which the program has to recognise. One call should do both. (The second program)
- A program cannot ask whether an occurrence exists. It asks for it and takes `Missing` as the answer. (The second program)
- A store in memory keeps every commit. One call should let go of what the named commits do not need. (QLM)
- A branch cannot be removed. Candidates that were rejected and kept on branches stay for good, and compaction keeps all that they reach. (The second program)

## Who does what

The team of each program writes and runs its own part in its own repository, since a program made here would show nothing. This repository answers questions, repairs faults and adds what is missing when it is general. Somebody who wrote neither side checks the report. Knotrail does not get a special way of running for one program.

## When

What does not depend on open parts of v0.9 can start on v0.8.0: the reference runs, the choice of inputs and the measurements of the existing implementations. The rest starts when saving [a graph and its session together](acceptance.md#what-stands-before-v09) is in main, and is repeated on the release candidate.

**What of this holds up v0.9:** only that the programs do on the candidate what they already do on v0.8.0, with equal results. The rest has to be reached before v0.10.
