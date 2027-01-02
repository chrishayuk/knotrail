# What a consumer declares to be restored completely

[Computation](compute.md) · [Storage for v0.9](storage-0.9.md)

**For v0.9.** The rules hold for v0.8.0 too, except where it says otherwise.

Knotrail can stop a session and go on in another process as if nothing had happened. That covers what it can see: the graph, what was observed, and results. **State that is kept anywhere else is lost, and the session goes on differently without anybody noticing.** This page says where each kind of state belongs.

## Where state belongs

| State | Where it goes |
|---|---|
| What was observed or decided from outside | An observation |
| A parameter that changes with experience | A result that reads itself at the tick before |
| Which computation is done, and on what | The graph |
| A count or a statistic that steers later decisions | A result that reads itself at the tick before |
| A total budget, such as the examples used so far | The same. Count logical work, because physical reads differ after a restart |
| The state of a random generator | The same, or its seed as an observation and the tick as its position |
| Work that waits for something | Nothing to do. A pending result is stored as pending |
| A model, a table or a file that does not change | Its digest, in the version of the operations or as an external resource in the graph |
| Settings that change an answer | In the version of the operations |
| A cache whose loss costs only time | Nowhere |
| What a call has cost, if it is only reported | Nowhere. If it steers a later decision, it is a statistic, see above |

Budgets in `Options` count one call and start again at the next, so there is nothing to restore. **But a limit also decides which corrections are accepted.** Since v0.9.0 the log [records the logical limit](session-format.md) under which each call was accepted, but it is only stored and read back. No call is held to it. So a consumer that holds a corrected step to its old limit still keeps that limit in a result or an observation of the step.

## What to declare

1. **`Operations::version`** covers everything that decides a result, a delay, a topic or an edit: code, settings, and the digest of each model or table. A strategy that is chosen at run time needs a name that changes when it does. It does not have to be stored itself.
2. **`method`** for an operation that can change on its own. The others then keep their results.
3. **The version of the codec** (new in v0.9). Change it when old bytes can no longer be read.
4. **The numerical rules** (new in v0.9): precision, the order in which numbers are added, and whatever else changes a bit. The order of uses in a row is stored, so a sum along the row is well defined. A sum in the order of threads is not.
5. **IDs that come from the cause and not from allocation.** The engine never renumbers. If an ID is made from what it stands for, such as a tick and a position, a replay gives the same one. If it is the next free number, it depends on what was tried and refused before.
6. **Names as text.** Numbers for labels or roles that a program gives out while it runs must not reach the graph or a value.

7. **Which parts are what.** Write down for each label and value whether it is observed, a result, or part of the graph that somebody chose. One that is put in the wrong place is either lost, or trusted without being computed again.

Nothing may depend on the time of day, on addresses in memory, on the order of a hash table or on how many threads there are, unless it is observed.

## How to find what was forgotten

1. Run a history in one process.
2. Run it again and end the process at some tick. Go on in a new process that is given only the repository and the code.
3. Compare every value, graph and refusal from then on, not only the next one.
4. Do it for a tick right before and right after something was learned, and while something is pending.

What differs was kept somewhere else. The [learner](performance.md#a-learner-that-is-stopped-and-goes-on) in this repository is tested in this way.

## When it does not fit

- A session cannot be stopped in the middle of a call. A call is accepted as a whole or leaves nothing. So there is nothing to roll back after a refusal, and a consumer needs no replay of its own for that.
- A consumer whose graph is not in ordered2 gets nothing of this until it keeps the graph there, or a projection of the part that matters.
- An operation that is not deterministic can be used only if its outcome is observed and not computed.
