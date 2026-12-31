# INVENT-007 A–E · When to enlarge a finite search

A native graph learner recovered the previously missing quartic and saved
10,750 evaluation visits by sharing a discovered branch on a second task.
A much cheaper search achieved the same coverage. The adaptive policy does
**not** establish an acquisition advantage over the strongest control.

Run `sh experiments/learn/invent007/run.sh` with Rust 1.88, cached dependencies
and Python 3.10+. It builds the standalone research worker, tests the
projection, creates five fresh databases and compares deterministic receipts
with [the recorded results](results/summary.json). Each held read, cut and
restoration starts a new process. Set WORK to an empty directory to retain the
native snapshots there. Only private temporary models are created.

## Comparison

The first 12 tasks reproduce INVENT-006. The other ten change coefficients,
signs, orientation, degree, offsets or exception structure. They include
deliberately difficult and deliberately favourable cases. Each fit sees only
the 49 scalar labels on 0…6 squared per task, in order. Later tasks are sent
in the same request but the Rust loop consults only the current table and
prior state. Names, formulas and held labels stay with the independent scorer.
The additional tasks and shifted inputs are development controls. No sealed
or independent consumer claim follows.

| Policy | Solved | Of 10 changed tasks | Search visits | Residual probes | Correct on solved tasks | Held work |
|---|---:|---:|---:|---:|---:|---:|
| Fixed grammar, 1 catalogue | 14/22 | 3 | 353,647,612 | 46,297 | 1,096/1,096 | 89,912 |
| Fixed grammar, all 14 | 16/22 | 5 | 2,889,581,730 | 311,340 | 1,220/1,220 | 108,610 |
| Extend on misses, first fitting family | 19/22 | 7 | 353,860,468 | 4,129,133 | 1,596/1,596 | 230,912 |
| Full extension, share repeated results | 19/22 | 7 | 353,934,948 | 6,194,549 | 1,596/1,596 | 209,112 |
| Adaptive, with structural diagnostics | 19/22 | 7 | 793,677,484 | 992,946 | 1,596/1,596 | 209,112 |

The three extension policies each get one caller catalogue. They solved
the same tasks. Total held work is comparable only on matched populations.
The assessor uses 100 pairs on 7…16 squared for polynomial tasks, and 24
pairs on 2…7 by 7…10 for the higher powers. All fitted programs also replay
their 49 teaching answers and training work counts exactly. Unsolved tasks
have no root and contribute no held answers.

## A and B · Limits and budget

The existing grammar tries one branch, a sum or a difference. Branches use
one of four input bindings and the finite INVENT-006 transition programs,
with at most three instructions per body, 96 visits per invocation and one
level of calls into previously eligible bodies. An acquisition budget
counts whole caller catalogues. A miss in the current cache alone does
not establish impossibility.

The adaptive worker independently projects **all** remaining admissible
original callers onto (6,6), (5,5), (4,4). All input bindings coincide
there. Even otherwise partial programs remain in the resulting superset
of 434 signatures when they return on those three points. No single, sum
or difference within that superset can fit the original challenge, either
doubled quartic, the rotated case or the fifth-degree case. The exhaustive
control confirmed all five absences. This certificate applies only to that
grammar, grant set and fuel. It costs 439,742,536 visits once, reported
even when extension already succeeded. It is a diagnostic after selection.

A projection match is inconclusive. The budget-one miss for (x+1)^y
recovered under the original full search. So did the double-linear target
that extension solved earlier. The exceptional point passed projection
but exhausted the original search without a fit. These cases distinguish
failure to find from impossibility under the declared bounds.

## C and D · Alternative structures

After a miss the extension can supply one or two uses of an earlier
branch, optionally transformed by a retained primitive body with an
original coordinate. For each resulting signature the solver subtracts
its contribution and solves the residual by the existing indexed lookup.
The adaptive variant first tests whether the residual's diagonal can even
match a cached single, sum or difference. It compares the lowest-work
candidate in each family using the full training grid, with stable order
on ties. It keeps these finalists executable. The index retains one
representative per response and the finalist set is deliberately bounded.
An extension failure can still trigger caller expansion if budget remains.
The cheap extension control stops after the first successful transform
choice and recomputes repeated branches. The wide control tries all
families and shares repeated branches whenever applicable.

At root 14 the challenge x⁴+x²y+y³ calls residual root 12 and new
intermediate 13. The chosen derived calculation is H(x,F(x,x)), where H
and F behave as product and squared product here. Its output receives no
separate label. It is an executable intermediate in this solution. New
transformation and reference templates were supplied by the study.
They were not invented. Subsequent discovery retains the selected base
machines. No independent promotion of the new intermediate is claimed.

## E · What to share

Root 21 for 2x⁴+x²y+y³ uses [19,20,20]. Its two ordered references to 20
reuse one evaluated result. A separate finalist evaluates two distinct
producers. Both score 100/100. Sharing reduces work from 37,000 to 26,250
on the shifted inputs. The same effect appeared for 2x²y²+x³+y³.
A different task, 2x+x²y+y³, retained six implementations and chose
a single-use decomposition. In one matched candidate the two calls
to a cheap term cost less than caching it, 2,499 versus 2,548 on the
teaching grid. Sharing costs one virtual write and one read per repeated
result. That model is supplied and is not a measurement of memory latency.

Disabling the product callee globally removed all 100 held answers for
the challenge. Clearing the intervention restored the exact answers,
traces and work. The cut disables a definition, not an individual use.

## Audit and limitations

Send JSONL to `transition NEW_PATH` with op `hierarchy`, query kind
`adaptive`, strategy `adaptive`, `extend`, `wide` or `fixed`, budget
0…14, and tasks containing 1…48 ordered 49-integer arrays. Read a result
on branch hierarchy via the existing query kind `read` with pin, root,
inputs and optional cut. The [adaptive receipt](results/adaptive-1.json)
records example node IDs, available bodies, attempts, diagnostics, reasons,
ordered references, winners and competing implementation roots.

Adaptive and wide emitted the **same native revision** despite different
search histories. Their decision records therefore need separate identity
from their executable graph. The external receipts capture the distinction.
The native snapshot stores the examples and executable alternatives,
without a complete acquisition audit or an automatic deployment permission.

Search visits include primary enumeration, catalogue evaluation, signature
materialisation, transformation work and any original-grammar certificate.
Residual probe counts cover exact index lookups. Neither counter includes
all comparisons, projection-set membership tests, vector arithmetic,
enumerator overhead, independent cold reads, graph I/O or CPU time. The
wall clock is available on the raw fit response, excluded from reproducible
comparisons. These results do not establish end-to-end speedup.
