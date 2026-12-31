# INVENT-008 A–H · Structural edits

The bounded constructor found a different quartic factorisation and a
fifth-degree solution. It also broke ten previously successful predictions.
The cheap INVENT-007 strategy remains a strong incumbent. Both solved 19
of 22 tasks completely. The new worker spent **23.4% more search visits**.

Research only. All controls use synthetic development tasks. New input
pairs are held out of fitting. The choice of tasks, edit operators, expansion
schedule and limits was supplied by researchers. There is no claim of
independent consumer qualification or discovery of a universal grammar.

## A–B · Connections and new intermediates

The original fixed grammar and its single caller catalogue run first on
the [22 INVENT-007 tasks](../invent007/check.py). It fits 14 on the 49
teaching pairs. On each miss the constructor receives the two input nodes,
a choice of ordered binary operators and the previously used instruction
machines. Machine outputs may feed arbitrary ports of subsequent machines.
It never receives a task name, labelled helper, desired arity of a solution
graph, designated third term, or instruction to look for a polynomial.

For x⁴+x²y+y³ the solution was **y³ + x(xy+x³)**. Two earlier machines
supply the products and cubes. In the [native receipt](results/main.json)
intermediate 1000006 computes xy+x³. The next task reuses it in
y³ + x(x³ + (xy+x³)). Interrupting 1000006 makes all 100 new pairs
unavailable on each of those tasks. Clearing the interruption restores
both. The worker also solved x⁵+y³ on 100/100 fresh pairs by composing
a cube and two subsequent products. It failed to fit the isolated exception
and (x+1)^y within these bounds. A miss gives no impossibility certificate.

## C–D · Reuse, sharing and the cost of interference

| Policy | Teaching fits | Fully correct tasks | Correct held on fits | Search visits | Index probes |
|---|---:|---:|---:|---:|---:|
| INVENT-007 cheap extension | 19 | 19 | 1,596/1,596 | 353,860,468 | 4,129,133 |
| Edits with earlier fragments and sharing | 20 | 19 | 1,686/1,696 | 436,601,321 | 150,957 |
| Withhold new fragments from future proposals | 20 | 18 | 1,676/1,696 | 429,667,679 | 136,283 |
| Duplicate occurrences and price each call | 20 | 18 | 1,676/1,696 | 435,437,568 | 151,429 |
| Allow bounded feedback too | 20 | 19 | 1,686/1,696 | 430,533,113 | 128,129 |

There were 1,820 held cases including unfitted tasks. Relative to
[the cheap control](../invent007/results/extend-1.json) the new coverage
added 100 correct answers and lost ten through refusal. For 2x²y²+x³+y³
the last product used 2x as its counter. All failures occurred at x=16.
The chosen product body needs 97 instructions at 32 but its bound is 96.
The trace reports 97 charged visits including the call site and 96 spent in
the failed machine. The other doubled quartic passed 100/100 with both
reuse and sharing, versus 90/100 with either removed. Those are whole-search
controls. Changing which proposals compete can also change discovery order
and the number of distinct candidates reached.

The primary and feedback runs emitted an identical arithmetic graph pin
with different work and search history. No winning arithmetic candidate
needed the extra feedback option. Search visits include execution of
candidate nodes on the teaching values, partial failures, original machine
enumeration and bank validation. Cached child outputs are reused for these
search measurements. The deployment ranking instead sums visits on the
reachable graph with a one-visit charge for each repeat lookup. Edit input
and operation nodes count towards work, while original roots retain the
INVENT-007 accounting. Probe counts cover residual index accesses.
Signature comparisons, graph commits, memory, candidate construction,
ranking and external cold verification are separate. These figures cannot
be interpreted as CPU or wall-clock speedups.

## E–F · Specialisation and recombination

The [set study](results/sets.json) runs the same graph constructor with a
different primitive vocabulary. Two separately named consumers initially
return the second set when the first is nonempty. Both reference producer
1000003. When only the second reverses its argument order, the global edit
fits the changed consumer but damages 30/49 cases of its sibling. The
worker tests alternatives on private Core revisions. Duplicating the body,
changing its operands and redirecting one use passes every stored lesson.
The two consumers then pass 512/512 shifted cases. Restoring the earlier
requirement reuses 1000003 and restores both traces. The historical pin
remains readable, and the stale write is refused.

A harder revision changes union to intersection. Another computation
uses that union inside symmetric difference. Substituting at the producer
damages 42/49 cases, which the full replay detects. A private duplicate
fixes the conflict. On reversing the requirement, **the answers return
but the original sharing does not**. The old producer survives inside
symmetric difference. The search for existing bodies checks only named
outputs, so it restores union at a different identity. Both revised and
restored targets pass 256/256. These four revisions examine 16, 1, 21
and 9 proposals and consume 27,707, 1,699, 36,202 and 15,814
qualification visits respectively. These costs are separate from fitting.

## G–H · Branch, recurrence and transfer

The inputs now encode sets over eight adjacent positions as bit masks.
Available operations are union, intersection, difference, an empty-set
gate and one step of rightward propagation within a permitted set. A
feedback edge can feed a result back to the first port, retaining the
second port. The evaluator stops on equality and refuses after eight
unsuccessful steps. Both the transition semantics and the stopping rule
are supplied. The choice of operator, ports and self-edge is searched.

| Set study | Fully correct tasks | Shifted answers | Search visits |
|---|---:|---:|---:|
| Full | 7/8 | 2,013/2,048 | 12,253,215 |
| Without feedback | 6/8 | 1,984/2,048 | 10,672,837 |
| Without promotion of fitted fragments | 7/8 | 2,013/2,048 | 7,876,979 |

When an outside source may enter a permitted set, the worker used a self-edge
and passed 256/256 against 227/256 with two unrolled steps. For a source
first restricted to the permitted set, it chose a single propagation step.
That fit all 49 lessons but only 221/256 new pairs. These related cases
were deliberately contrasted after observing the single-step failure.
Offering earlier fragments did not improve the set results. A synthetic
change of vocabulary demonstrates portability of the implementation,
without evidence of a cross-domain learning advantage.

## Replay and boundaries

Run `sh experiments/learn/invent008/run.sh` with cached Rust 1.88
dependencies and Python 3.10+. Set WORK to an empty directory to keep the
five-revision set database and the other snapshots at known paths.
[check.py](check.py) supplies the anonymous teaching grids and scores cold
queries. [compare.py](compare.py) checks contrasts. The [summary](results/summary.json)
excludes timing. Raw timings are available on the fit response.

The research CLI is `transition PATH` with one JSON object per line.
Use op `hierarchy` and query kind `editfit` on a fresh path, with 1–32
tasks of 49 signed answers each in x-major order on 0…6 squared. Set
`sets`, `promote`, `share` and `feedback` as booleans. Query kind
`read` takes pin, root, inputs and optional cut. The set-only
`specialise` accepts current pin, root and 49 revised answers. It replaces
that task's evidence in the new revision and checks all current bindings.
Use only trusted private research models. Recording rejected trials and
search work requires keeping the external receipts alongside native pins.

Search first checks earlier proposals, then enumerates ordered operand
pairs and operators. New results can occupy both inputs or either input
opposite an original coordinate. The constructor indexes the final
addition and subtraction joins. For sets it scans ordered pairs up to the
same nominal cap of 40,000 expansion trials. Indexed final joins, initial
offers and completion of an operator group may add trials beyond that
cap. It retains one representative per observed non-target signature and
prices target fits on the teaching grid. Signature pruning is temporary.
Only identical syntax is shared at native emission. Withholding promotion
applies to newly edited fragments. Earlier machines remain available.
The revision policy is first passing, in order of named-body reuse,
global substitution and private duplication. It never reads held labels.

## G follow-up · A retained edit can change a different computation

The original promotion control reuses fitted fragments. This additional development control asks whether the edit itself can be stored and used on another operator. See [cold replay](transfer.py), [receipts](results/transfer.json) and [native mapping](../derive/src/bin/transition/recipe.rs).

Two named computations initially execute one shared conditional. The existing revision search sees 49 changed answers for the second consumer. It tests ten proposals, spending 2,940 qualification visits before a local operand reversal satisfies both consumers. The capture operation compares the two pinned versions of that binding. It records a new executable rewrite node in the source repository, an explicit instruction to create a private copy, preservation of the operator, and two ordered connections to source slots 1 and 0. The occurrence IDs of the source operands are never used to address the destination graph.

A cold process opens the program by pin and root. On an independent graph with two consumers of set difference, the original correction search receives the same legal proposals as before. The transferred edit is applied to the target binding and tried first. All candidates must pass the 49 new answers and all 49 sibling answers before commit. A second source correction changes the conditional to intersection instead.

| Target change | No prior | Reversal prior | Intersection prior |
|---|---:|---:|---:|
| Reverse difference | 14 trials / 4,116 visits | 1 / 294 | 15 / 4,410 |
| Change difference to intersection | 15 / 4,410 | 15 / 4,410 | 1 / 294 |

The reversal was wrong on 42/49 changed lessons for the second target. The checker refused it. All three orders reached the same final pin within each target. Each passed 256 shifted cases for the revised consumer and 256 for its sibling. The original pin remained executable. This is a positive test of an acquired edit passing between operators and a negative control for its applicability. The fixed first proposal matching each target would tie the appropriate prior. The investigator picked the source, the binding, the time to capture and the transfer opportunity. No learned selector or generalisation across arbitrary edits is implied.

The supplied rewrite grammar is limited to fresh local or in-place binary corrections, a preserved or replaced opcode, and an unambiguous permutation of two inputs. It rejects new input sources and recurrent bodies. The archive stores the correction and the mapping together. Target issuance alone cannot identify which prior was tried. Retain the per-arm trial receipts. Charges exclude initial task fits, extraction, candidate assembly, I/O and external verification. Source correction costs were 2,940 and 4,410 visits before transfer. Nothing here establishes a lifetime speedup.

The extra query `capture` takes the immediately post-correction pin and binding root on a disposable source. Pass `prior` with the source path, resulting pin and program ID to `specialise` on a separate disposable destination. The same executor reconstructs the proposed rewrite from native rows with no fit-time cache.
