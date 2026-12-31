# INVENT-PRESERVE-001–016 | What survives a change?

**Six edits meet the original population contract. Every one of the 455 edits has a permitted history on which it loses a protected outcome.** The choice of what to preserve changes the answer. The zero-loss population objective was retained throughout.

[Protocol frozen at de19df84](PROTOCOL.md) · [Exact results](evidence/report.json) · [Proof steps](evidence/proof.json) · [Release review](REVIEW.md)

## 001 · A three-reading counterexample

The incumbent and the highest-utility proposal both check at ticks 28 and 32 following a weak first signal. Give them the same recurring history with onset 15, useful readings at **36, 37 and 38** and zero elsewhere. This history is in the support of the original experiment.

| Policy | Paid checks | Lessons | Recovery | Child |
|---|---|---|---|---|
| Incumbent | 28, 32, 36 | 37 and 38 | Yes | Yes |
| Proposed | 28, 32, 52 | None | No | No |

The candidate moves the final check on the twice-weak route from 36 to 52. A second edit moves another route from 52 to 56. This policy has a higher expected utility by 14.4076 units per three-bank round before charging discovery. Its exact paired changes illustrate the cost of that improvement.

| Endpoint | Gains | Losses | Net, percentage points |
|---|---:|---:|---:|
| Ordinary recovery | 1.071% | 1.071% | 0 |
| Ordinary child | 1.543% | 1.543% | 0 |
| Recurring recovery | 2.237% | 2.103% | +0.134 |
| Recurring child | 3.458% | 2.966% | +0.492 |

The prior exact scorer reproduced all 455 legal alternatives. Fifteen preserve both population rates in the two protected banks. Six also increase late child acquisition and repay the fixed 554,247.426 discovery bill over 100,000 rounds. The exact same six were found in the previous study. No edit preserves every individual success across both banks. This conclusion is limited to the supplied edit space.

## 002–006 · Which parts matter?

A scope here is one edit, one of two banks and one of 25 possible onset times. The 22,750 scopes overlap and are an exhaustive catalogue, not independent statistical samples. Every history has 64 ticks. An available tick succeeds independently with probability 193/200. Unavailable ticks always fail. Three paid tests govern subsequent execution. Recovery needs a successful lesson and child acquisition needs a lesson of each parity.

The backwards compiler in [finite.py](finite.py) follows the actual audit tree and carries the active flag and two lesson bits. It merges identical subtrees and removes tests with identical children. Once both lesson bits are present, later work cannot change these endpoints. That cut is invalid for utility, fuel, lesson provenance or revision history.

| Property, overlapping scopes | Count |
|---|---:|
| No modified address reachable | 2,156 |
| Changed address outside the protected dependency cone | 2,156 |
| Identical endpoint functions on the same tape | 5,778 |
| No individual loss, allowing improvements | 6,327 |
| Same reduced branching structure after removing clock names | 13,243 |
| Exactly equal marginal recovery and child rates | 13,255 |

The two dependency checks tie on this fixture. An unchanged set of influential clocks alone is insufficient. On the held edits, that simpler criterion would assert 282 incorrect ties.

**Why clock names can sometimes be removed.** Each remaining branch reads a fresh, independent bit with the same declared success probability. At a terminal the outcome is fixed. At an internal node the probabilities are the weighted sum of its two children's probabilities. Equal reduced trees after erasing clock names therefore induce equal output distributions by induction. They may consume different bits on a particular tape. Correlation, tick-specific reliability or a measurement involving time or cost requires requalification.

The second compiler in [forward.rs](src/forward.rs) enumerates reachable paired states forwards, sharing one input bit per tick. Its 18,840,691 transitions agreed with the backwards analysis on all six gain, loss and lesson-set existence flags in every scope. The separate earlier rational scorer checked every candidate's aggregate endpoint deltas and each conditional equality. No claim depends on failing to find a counterexample.

## 007–011 · Learning and challenging an explanation

The training population consists of 29 single-address edits × 50 scopes. A Rust learner minimises disagreement with measured exact conditional ties over seven **supplied** predicates. All minimum-error predicates must agree to propose equality. It receives only seven booleans and the training label. On cold prediction it receives seven booleans only. The two selected predicates compare time-erased trees for lesson sets and for measured endpoints. Both individually match the combined decisions here. This establishes bounded selection among supplied comparisons. It gives no evidence that combining them helps or that the learner invented the clock-removal rule.

| Frozen double-address evaluation | Count |
|---|---:|
| Previously unseen edits | 426 |
| Test scopes | 21,300 |
| True distribution ties | 12,162 |
| Proposed and independently confirmed | 12,150 |
| False proposals | 0 |
| Missed ties | 12 |
| Confirmed ties with individual damage possible | 6,934 |

The held edits use the same base policy and onset laws. The model has no access to the independent scorer. For auditing, all outcomes are generated offline and held labels are excluded from the fit and prediction inputs. A separate structure-only pass regenerated the same proposals without executing candidate outcomes. The original Rust simulator replayed 46,476 realisable loss witnesses. There can be several witnesses per scope. Replay checks both endpoint values and the lesson masks.

For a single edit moving 36 to 52, the clock comparison certifies the ordinary bank at 25/25 onsets. Disable tick 52 in both executions and certification falls to 0/25. Recovery falls by 15.499 points and child acquisition by 14.956. Disabling tick 0 instead leaves the original result unchanged. This was a diagnostic intervention chosen after seeing the edit.

The [native review fixture](evidence/states.jsonl) records a qualified population finding, supersession, invalidity in the changed scope and return to the original scope. The last record is simultaneously qualified, superseded, valid in scope, retained and denied both execution and promotion. These lifecycle transitions are scripted. No review deploys anything. The cold predictions on the original model pin remain byte-identical after all four review revisions.

### An independently checked algebraic explanation

In a separate integer-ring exercise, the search received two expression trees. Powers were supplied as repeated multiplication. Breadth-first search considered all legal local commutations, reassociations, distributions and inverse distributions. The accepted derivation took 5,622 attempted rewrites, including duplicates, and 653 visited expressions.

1. Move the cube to the left, giving \(y^3+(x^4+x^2y)\).
2. Swap the two terms in parentheses, giving \(y^3+(x^2y+x^4)\).
3. Factor their common left operand, giving \(y^3+x^2(y+x^2)\).
4. Reassociate the two factors of \(x\), giving \(y^3+x(x(y+x^2))\).
5. Distribute the inner product, giving \(y^3+x(xy+x^3)\).

Each rule and ordered child address was written to Core. A fresh process reopened the sequence. The [independent kernel](check.py) matches every rule against the actual subexpression, enforces repeated operands and compares the complete final tree with the target. It contains no search import. All 36 substitutions, including compound operands, verified. All 36 mismatched targets and five single-step deletions were refused. Two compound controls exhausted 100,000 fresh rewrite attempts each. Such failures remain unresolved. These are substitutions of the same structural pattern, with no independent Maths qualification yet.

The expressions require nine and eight arithmetic operations respectively when each tree occurrence is charged. Checked signed 8-bit evaluation on the initial −8…8 grid showed no disagreement. An exploratory signed 16-bit grid from −32 to 32 produced eight. For \(x=-14,y=-32\), the first expression overflows at \(x^4=38,416\). The second returns −624. The ring proof grants no checked-integer or fuel equivalence.

## 012 · What can change later?

With the two original parity bits, appending an identical additional lesson cannot separate two identical masks. The exhaustive analysis found no scope with identical endpoint functions but different mask functions. Historical lesson sources are richer than that state.

A post hoc [continuation control](evidence/futures.json) reuses 65,536 previously measured protected histories and the best population edit. Both acquired the child on 61,584. The sets of successful lesson times differed on 38,089 of those. On each such comparison we tested removing the lesson at the same clock from both completed lesson sets. There existed a withdrawal favouring the incumbent on 1,055 histories and one favouring the candidate on 1,292. These counts can overlap. This tests evidence removal after execution, without re-running the policy on a changed tape.

A separate sibling needs one spare use after serving the policy under an illustrative allowance of eight uses. Its access was lost 2,356 times and gained 919 times among jointly successful histories. This is an opportunity-cost calculation from measured visits, with no extra sibling policy trained. It is not a claim that the original experiment imposed this resource limit.

## 013–015 · Independent transfer remains open

The [consumer protocol](TRANSFER.md) specifies separate Zero, Maths and QLM challenges. No private data was used. The consumer engineering fixtures and the synthetic ring proof cannot qualify scientific transfer. INVENT-CONTROL-032 remains open.

## 016 · Economics and repetition

[Per-process measurements](evidence/cost.json) include training, failed search, graph persistence, reopening, scoring, comparisons, file and process overhead. One run used 15.73 CPU seconds across recorded child processes, 24.78 seconds elapsed and 146.8 MB maximum individual RSS. Compilation, harness orchestration, independent consumer checks and the separate locality study are outside those timings.

| Operation | CPU seconds |
|---|---:|
| Structural and joint analysis, including target generation | 1.814 |
| Split, fit and cold prediction | 0.150 |
| Structure-only pass on double edits | 0.743 |
| Independent forward reachability, all edits | 0.135 |
| Original direct exact population baseline, all edits | 0.413 |
| Original simulator witness replay | 0.137 |
| Regenerate 16 prior panels, execute and compute statistical screens | 10.388 |

The workloads differ. The exact baseline directly answers the population question more cheaply here than the structural pass. The latter also offers explanatory structure. The statistical run covers all 16 panels, including the previous challenge instrumentation. It reproduced the panel digest and fixed approval counts. There is no established economic advantage for the acquired comparator.

Run `bash run.sh` from this directory with Rust 1.88, cached locked dependencies, Python 3.12, NumPy and SciPy. Run with Python assertions enabled. The script builds in a temporary target directory unless CARGO_TARGET_DIR is set. It prints the fresh receipt directory, checks the model after reopening and compares 22 deterministic output hashes. Runtime measurements are excluded from hash equality. See [release review](REVIEW.md) for the separate engineering reproductions.
