# Experimental incremental execution

**Prototype. The API will change.** Enable the `compute` feature to try it. It runs over [ordered2](ordered2.md) graphs.

Change one weight, add an observation or replace a result, and only the operations it can affect are examined. The answer must equal a run from nothing, bit for bit, now and on every later input.

## Who does what

| Knotrail | Consumer |
|---|---|
| Follows ordered dependencies through the graph | Declares every dependency as a use |
| Orders and schedules operations | Implements them as deterministic functions |
| Decides what to run and what to keep | Names its implementation and outside resources in `version` |
| Keeps, replaces and explains results | Says which values are safe to compare by content alone |

A consumer implements `Operations`. Knotrail never interprets a label, a value or a delay.

## Causes

> Equal current outputs never imply equivalent future computation.

Each result has a cause: a digest of the operation's version, occurrence and declaration, each ordered use, and the cause of every input. Observations and replacements count too. A result is reused only while its cause is unchanged.

Two operations with equal outputs and different causes stay distinct. So do two identical uses of one target. This is stricter than comparing outputs and sometimes repeats work.

A consumer can mark an operation as transparent. Its readers then depend on its value's identity and not on its history, so a change can stop there. **This is only safe if the identity covers everything a later operation could read**, hidden state included.

## Time

Each observation is one tick. A use can read an earlier tick, so state and delayed effects are ordinary dependencies. A cycle needs at least one delayed use. Observed values apply to their own tick only.

`Session` holds one graph revision over all ticks so far.

| Call | Starts from |
|---|---|
| `observe` | Operations with new or expired observations, and delayed uses |
| `revise` | Operations whose declaration or uses differ between two commits |
| `intervene` | One operation at one tick |

Everything downstream is examined in dependency order. The trace says whether each operation ran, kept its cause, was remembered from an earlier pass, was replaced, or was out of reach. Independent operations can run on several threads without changing results or the trace.

A refused or cancelled pass changes nothing. Its partial results are dropped. The operation limit counts reused operations too, so a refusal does not depend on what was kept.

## Evidence

- Twelve random histories of 40 steps mix graph edits, observations, replacements, refusals, thread counts and returns to the first revision. Every result and cause equals a run from repacked storage after each step.
- Separate tests cover the four cases the [acceptance test](../roadmap.md#v04-acceptance-test) requires.
- Six deliberate faults in the engine each fail at least one test.

The acceptance sequence was also run by hand on a trained QLM block, with QLM's code as the operations. The graph holds 28 positions and 351 weighted reads. After every step a new process rebuilt the results from storage and also compared each row with QLM's ordinary run.

| Step | Warm operations | Cold operations | Warm ms | Cold ms |
|---|---:|---:|---:|---:|
| Change one weight, output unchanged | 4 | 111 | 6.2 | 76.6 |
| Continue, and the output now differs | 55 | 166 | 37.6 | 112.5 |
| Change one of two identical reads | 6 | 166 | 9.4 | 114.8 |
| New token after a cancelled attempt | 53 | 221 | 38.7 | 153.9 |
| Return to the first revision | 4 | 221 | 6.7 | 154.1 |

All rows matched bit for bit. These are single timings on a busy machine and exclude loading. The run covers the block with read weights fixed in the graph. It does not cover QLM's exact memory, mixture or learned routing. Making an ineligible use eligible was tested only on synthetic operations.

## Not done yet

- Results live in memory. A new process starts cold.
- `observe` computes every operation. There is no on-demand evaluation of one result.
- Planning visits everything downstream before running, even when a transparent value would stop the change early.
- History grows with every tick and is never trimmed.
- A dependency the consumer forgets to declare cannot be detected.
- Bytes read are not reported.
