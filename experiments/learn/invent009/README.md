# INVENT-009 · Learning transferable graph corrections

**Remembering the discovery order reproduced every proposed edit and
destination revision** in the matched tests. The executable mappings
transferred across synthetic vocabularies, but this finite experiment
found no incremental benefit from their execution. The available fresh
search already covered every possible correction.

The [results](results/summary.json) cover a deliberately small research
language with three ordered input occurrences, five nonidentity permutations
and one editable binding per episode. Vocabulary, arity, observable cue,
permission to isolate a use, evidence and search limits are supplied.
No production changes or external datasets are involved.

## A–B · Detection and extraction

The [teacher](results/training.json) receives 19 anonymous arithmetic
corrections. Each has 49 development rows. It tests the five admissible
permutations in lexicographic order, stopping at the first complete fit.
The observer compares the original and corrected operand edges on
successive cold-readable Core revisions. It derives destination positions
relative to the old ordered ports. Identity, foreign operands and
ambiguous repeated references cannot supply a new mapping.

Three transpositions recur six times each. A singleton rotation misses
the two-occurrence admission threshold. The three acquired programs
are native mapping nodes with ordered references to argument slots.
Their evidence refers to the corrected roots and the preceding revision
remains executable. The destination uses a disjoint range of operand IDs.
A separate binding check rejects a missing slot, an aliased reference and
a revision from before capture. Source identity has no predictive role.

## C–D · Context and applicability

Three arbitrary context values systematically predict the three swaps
in the teaching population. The worker ranks eligible offers by support
under the current cue, then by total support, then by stable enumeration
order. This is a supplied frequency model. It does not discover the
cue vocabulary. Each held check uses 64 additional triples per episode,
sampled with replacement from input values excluded during fitting.

| Correct programs after one offer, out of 18 | Fixed first | Efficient fresh | Order only | Acquired mapping |
|---|---:|---:|---:|---:|
| Arithmetic | 6 | 12 | 18 | 18 |
| Sets | 6 | 6 | 18 | 18 |
| Relations | 6 | 12 | 18 | 18 |
| Same relations with cue meanings rotated | 6 | 10 | 0 | 0 |
| Set corrections requiring rotations | 0 | 1 | 0 | 0 |

Fixed-first values use the first complete teaching fit in the unrestricted
run. Those fits were also perfect on held inputs. The efficient fresh
strategy drops any permutation leaving a currently wrong row unchanged
and tries unmatched, distinct-value rows first. The exclusion test is
necessary but insufficient. It consumes additional comparisons. An
independent seeded random order on the relation panel succeeded twice
on the first try. Eight additional orders achieved 3–5 first successes.
All reached 18/18 with the five-offer allowance. These are reorderings
of the same panel.

The [order-only reader](results/relations-order-1.json) reads support and
ordinal candidate keys. It does not read the mapping slots or execute
the learned programs. It reconstructs each proposal from the supplied
enumerator. This strong control is possible because a stable ordinal
identifies every legal edit here. It tied the acquired programs exactly
on order, tested wiring, expression work and resulting revision pins
in all five panels at both caps. With five offers all four strategies
reached 18/18 on each panel, including the misleading context.

## E–F · Coexistence and composition

Nine episodes on each transfer panel contain another consumer of the same
body. Applying a global correction would damage its predictions. A global
trial must preserve every protected teaching answer. That restriction
blocked all nine shared corrections on the relation panel and all nine on
its shifted counterpart. The local strategy redirects only the affected
use. On each panel the original and revised snapshots both reproduced
all 576 protected held answers. The choice to isolate when there is a
sibling is a fixed safety rule, not an acquired preference.

An explicitly bounded pass composes every ordered pair of the three
observed swaps. Nine trials yield two additional nonidentity mappings
after deduplication. The worker retains ordered parent references and a
flattened three-port execution for each. It cannot feed these derived
mappings back into discovery. This is the limited transformation-of-
transformations diagnostic. The composition law and stopping rule are
supplied. A second teacher with only the 18 transposition episodes and
**no rotation observations** recovered the same two derivations and
identical destination revisions.

| Set rotation control | Complete out of 18 | Expression evaluations | Assigned slots |
|---|---:|---:|---:|
| Acquired swaps alone | 0 | 968 | 162 |
| Execute ordered parent chains | 18 | 1,860 | 324 |
| Flatten the chains | 18 | 1,860 | 243 |
| Remember the search order only | 18 | 1,860 | 243 |
| Efficient fresh search | 18 | 1,802 | 159 |

The [parent chains](results/compose-apply-5.json) show each intermediate
port order. The two executable modes and order-only search generate the
same destination graph. Fewer slot assignments do not establish a wall
clock saving. Restricting the vocabulary to swaps removes both required
solutions. That restricted comparison cannot establish an advantage over
fresh enumeration.

## G–H · Retention and contrary evidence

Nine paired synthetic worlds give two distinct input occurrences the same
value on every teaching row. Swapping two ports and rotating all three then
give identical teaching answers in each pair. First-fit commits 18 times
but only nine programs pass all held triples. The [agreement guard](results/alias-guard.json)
enumerates all five, detects multiple surviving assignments, and withholds
all 18. Adding the same supplied distinguishing input (1, 2, 4) to every
episode resolves every pair, restoring 18/18 complete programs under both
strategies. These are fresh matched fits with additional evidence. The
learner did not choose that input.

The source mapping catalogue was cold-read before and after the transfer
runs. Every re-read matched, old destination pins remained executable, and
sibling identity was protected during local revisions. A resulting
destination pin does not identify the selection history. The external
receipts distinguish the ranking, chosen source and rejected trials.

## I–J · Transfer and cost

Arithmetic evaluates 4x−2y−z by left-folding the binary operation
2a−b. Set operations advance a masked frontier one position. Relation
masks encode ordered pairs on a two-element universe and compose in order.
The same program interpreter and candidate selection run on all three
vocabularies. The scorer independently computes the answers. This tests
structural transfer inside a supplied ternary interface. It does not
establish a domain-general advantage.

Across 54 aligned episodes at the full cap, prior ordering and executable
reuse each cost 5,292 ternary evaluations. Efficient fresh search used
5,352, plus 7,241 equality-filter checks. Both spent another 6,615
evaluations verifying the snapshots. Source fitting and verification
cost 1,895 + 2,352 more evaluations. The saving of 60 therefore does not
repay dedicated source acquisition. Ignoring all other costs and assuming
identical reuse, the source would take 71 such panels to repay. On
shifted relations the executable prior cost 1,816 versus 1,780 for
efficient fresh. Do not pool held answers across dependent variants.

The work field includes the incumbent run, mismatches through first
failure and actual checks of threatened siblings. Audit counts replay of
original and accepted snapshots. Ranking, extraction, slot assignments,
filter comparisons, offline assessment, file I/O and held reads are
separate. Each regular 18-episode panel also spends 4,410 offline
evaluations scoring every candidate to completion. Those scores never
influence the primary decision. The separate development export includes
180 more events and 44,100 offline evaluations.

## Reproduce

Run `sh experiments/learn/invent009/run.sh` with cached Rust 1.88 and
Python 3.10+. WORK can name an empty output directory. The runner retains
native models, full decisions and two JSONL files in that directory.
The development files join on event and offer. Each event has five arms,
one group, and features ordered as cue, shared flag, incumbent error count,
then counts of errors where ports 0/1, 1/2 and 2/0 carry equal values.
Labels are separate. The development hash file is checked independently.

The standalone research binary `transform PATH` accepts JSONL. The fit
request uses a fresh path, policy, prior (optional path and pin), limit
1–5, seed and 1–128 synthetic episodes. Each episode supplies vocabulary,
shared flag, cue, salt for node allocation, inputs and labels. Other
operations are read (pin and inputs), audit (source pin) and bind
(program, source pin and three distinct occurrence IDs). See [the
client](check.py) and [the independent environments](cases.py).

## Additional tests of retention and second-order edits

The [follow-up](results/extension.json) uses two disposable branches and a new synthetic seed. The public bind operation runs the second learned mapping on the **actual three slot occurrence IDs of the first**. The remap client only accepts a permutation preserving the independently stored composite operation. It redirects both flattened mappings from six private slots to the three source occurrences, leaving the source and ordered derivations intact. Reopening the original, rebound and original revisions in sequence reproduces the same destination commit, trials, 18/18 set corrections, 1,152/1,152 held values and 576 protected values per run. This demonstrates bounded rewriting of the representation of a learned transformation. The caller supplies the target, composition rule, permission to share, required semantics and single pass. No recursive self-improvement or storage reduction follows. The earlier occurrences remain in the graph.

A separate exploratory test keeps all programs and asks whether to keep a mapping active for one more investigation. Each case pays for one previous trial. Only its success flag reaches the selector. In two 18-case set blocks, the authority worker learns incremental fit relative to efficient fresh search. It holds out whole blocks during training. Four relation blocks test the choice. Each includes 18 new cases. In two, the link between cue and correction persists across the two trials. In two, the link reverses. An external scorer evaluates both branches and checks generalisation. No test outcome reaches the selector.

| One proposal per case | Stable, out of 36 | Reversed, out of 36 |
|---|---:|---:|
| Always use inherited order | 18 | 18 |
| Always use efficient fresh search | 24 | 24 |
| Keep after success | 30 | 12 |
| Learn from the result flag | 30 | 12 |

The learned choice agrees with a one-bit rule. Across both conditions it loses six successes to efficient fresh search. The comparison scores retrospective opportunity at an equal action cap. Paid probes, training, evaluations per offer and earning back the prior are separate questions. The test supplies the previous observation and selects active eligibility. It does not decide permanent deletion.
