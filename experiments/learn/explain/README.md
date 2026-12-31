# INVENT-EXPLAIN-001–016 | Reusable derivations and individual preservation

[Pre-fit protocol](PROTOCOL.md) · [Lean proofs](results/Explain.lean) · [Guard assessment](results/product.json) · [Zero source audit](ZERO-AUDIT.md) · [Alpha review](REVIEW.md)

**A repeated fragment of two proofs became a general lemma. A second acquired proof references that lemma twice. Lean checked the resulting integer identities.** In the separate preservation experiment, an observable guard preserved every individual lesson. Only the version allowed an extra paid observation increased late acquisition.

Everything here is local research. No deployment permission, production change or publication. The underlying observation model, rewrite operations, trusted kernel and objectives are external to the learner. The new Rust workspace only hosts the experiment.

## Individual preservation with a conditional combination

The prior incumbent has audit clock tree `[28,32,40,36,48,44,52]`. Its highest-utility challenger has `[28,32,40,52,48,44,56]`. They share the first two decisions. When the last clock differs, one experimental family can use either clock. The other can use the earlier clock and optionally pay for the later one. Each investigation costs one unit. Subsequent successful and failed uses earn four and lose eight respectively. Utility sums expected returns from one ordinary, one recurring and one late episode.

The fit uses 1,024 simulated histories per bank. For the same-budget family it searches 243 conjunctions of first and second readings, current activity and two acquired lesson flags. The extension family also sees the paid earlier reading and searches 729 conjunctions. Each attribute can be ignored or tested for either value. Reject every observed protected loss, then rank by late child gain, net utility and fewer conditions. The budgets and legal clocks are supplied. No future outcome or environment label is a guard input.

| Strategy | Individual preservation | Late child | Expected paid checks per three episodes | Net utility |
|---|---|---:|---:|---:|
| Original | Yes | 0% | 9.000 | 96.679 |
| Challenger alone | No | 50.55% | 9.000 | 111.087 |
| Learned choice, cap 3 | Yes | 0% | 9.000 | 98.121 |
| Always buy both differing clocks | Yes | 50.55% | 11.286 | 119.666 |
| Buy after weak third reading | Yes | 50.55% | 10.194 | 116.165 |
| Buy while child incomplete | Yes | 50.55% | 10.067 | 114.537 |
| Learned conditional retry, cap 4 | Yes | 50.55% | 10.642 | **122.612** |
| Later when inactive, tick 53 | Yes | 56.16% | 10.875 | 120.225 |
| Later when inactive, tick 59 | Yes | **89.86%** | 11.300 | 112.848 |

The three-check rule switches to the later reading if execution is already active at the earlier clock. The four-check rule keeps the original reading and purchases the later one if execution is inactive at that point. It pays for a fourth observation on every late episode. Its extra budget is essential. The final two comparisons are post hoc controls from sweeping ticks 53–63 after the last possible incumbent check. Tick 53 maximises utility and tick 59 maximises acquisition in that conditional sweep. Nine unconditional clocks and all eleven inactive-only clocks pass individual preservation on the protected support. No claim of optimality beyond the tests.

**Why three can be insufficient.** Consider two allowed tapes whose only useful bits are 36–38 or 52–54. Both preceding checks at 28 and 32 fail and no intervening execution occurs. All observable features at the decision are identical. At 36 the first world can acquire a child. At 52 only the second can. Preserving the first success with certainty forces the earlier check. Every late onset in the original law also has this same prefix. A randomised rule cannot guarantee both. This impossibility applies to these alternatives, prefix, observations and budget. Earlier experiments did not exhaust all possible policies.

[Exact enumeration](product.py) follows the two machines on each shared observation and accumulates integer probability weights for every permitted history. The incumbent and challenger agree exactly with the earlier marginal solver. A separate [Rust checker](src/bin/universal.rs) explored arbitrary input bits for all 64 ticks, merging identical joint states. It checked retention of every acquired parity, a stronger property than the two protected success indicators. Neither learned rule lost a parity. Only the four-check guard could add one. The unrestricted challenger could both gain and lose. This verifies the fixed machine semantics. There is no assertion about sharing an investigation pool with other consumers.

## 001–004 · Discovering interchangeable and irrelevant evidence

In 48 synthetic Boolean circuits, the discoverer gets evaluations, a six-source domain and the possibility of a permutation. It proposes a correspondence consistent with prior observations. A separate evaluator returns a distinguishing assignment or checks the full table. One source is absorbed by existing logic. Every bit flip is tested to establish irrelevance. Short-circuit evaluation supplies the order and fuel controls.

* 48/48 correspondences verified after 226 failed proposals. All 48 irrelevant sources were identified. Twelve deliberately incompatible cases exhausted the permutation class. Different true-assignment counts independently prove these cannot be permutations.
* In all 48, reversing the order preserved answers under unlimited execution, changed some read costs, and changed whether at least one input could be evaluated within two reads.
* The proposed permutation also has to preserve the joint probability law. All 48 passed with independent uniform evidence. With changed reliabilities eight passed and 40 changed the probability of a true answer. When two sources shared an origin, ten passed, 34 changed that probability and four still tied without this certificate. Those four remain unresolved by this method.

These [results](results/correspondences.json) concern the first proposed correspondence in a supplied class. They do not exclude a different valid map under a changed law. Marginal correctness alone cannot establish independence.

## 005–008 · Acquiring a lemma

A second fresh derivation required 707 trial rewrites. Its target was deliberately selected to share structure with the prior polynomial. This is a favourable transfer study. The learner inspected all contiguous proof fragments of length at least two, removed their common address prefixes and found six shared patterns. It selected the longest and generalised the two source and target pairs by retaining common operators and replacing mismatched subtrees consistently.

The result, for arbitrary mathematical integers, is

\[
((a b)c)+((a b)d)=a(bd+bc).
\]

The four steps commute the summands, factor the shared product, reassociate and distribute. The initial permissive occurrence pattern and both one-equality relaxations fail. The checker requires the same first factor and the same second factor in the two products. [Three explicit counterexamples](results/mining.json) record why. This is a generalisation of two supplied examples under five supplied rewrite schemas. It does not discover the axioms of arithmetic.

The native graph contains typed Sum, Product and Variable occurrences, repeated argument references, ordered steps with explicit addresses and separate guard predicates. After a fresh process read, breadth-first search over valid lemma applications reached a new supplied goal after 31 site checks. Two distinct uses reference the same lemma node. The second revision stores those uses and their target addresses. The reader reconstructs all eight elementary instructions. Suppressing access to the parent prevents expansion. Removing the temporary cut restores the complete result, and the prior revision remains byte-identical. This is an interpreter intervention, not a durable grant revocation.

## 009–012 · Independent checking and semantics

[The unchanged kernel](../preserve/check.py) replays every primitive rewrite. The [Lean export](results/Explain.lean) separately proves the original five-step polynomial, the general four-step lemma, the expanded eight-step composition and a second proof which invokes the acquired lemma twice. Lean 4.37.1 checked all four using only Init. Its axiom report lists propext for each. Swapping two operands in the second use produces a type mismatch. Lean verifies the integer identities. It does not certify the learner, graph serialisation, guard implementation or machine arithmetic.

* Under checked signed 8-bit evaluation 512 of 6,561 operand tuples differed. With −16, −16, −4 and 4, the shared intermediate 256 overflows while the factored form returns zero.
* Under a shared budget of ten arithmetic operations, two factored subexpressions cost nine together. Reversing either derivation alone costs ten. Reversing both costs eleven. Each local change passes in the original context. The combination exceeds the limit.
* All eight single-step deletions of the expanded second proof were refused. The 24 changed transfer targets also differed under independent polynomial normalisation. Exhausting a search budget alone never disqualifies an identity.

## 013–015 · Cumulative reasoning and fresh controls

[Twenty-four positive targets](results/controls.json) substitute compound terms, add contexts or require two uses. They share a supplied identity family. Counts cover generated neighbours or site tests, which have different costs. Every successful trace is checked after expansion. The budget is 10,000 attempted moves or sites per task.

| Method | Verified | Attempts | Elementary proof steps over successes |
|---|---:|---:|---:|
| Fresh breadth-first | 3/24 | 219,931 | 11 |
| Fresh matching context and bidirectional search | 24/24 | 5,402 | 139 |
| Replay remembered instruction sequence at candidate sites | 24/24 | 860 | 144 |
| Match and use the lemma | 24/24 | 860 | 144 |
| Sparse polynomial normalisation | 24/24 equal | Different work unit | No trace |

The simple instruction memory matches the lemma's search counts. Fresh bidirectional reasoning sometimes finds shorter paths. Sparse normalisation was the fastest equality decision on this run. The lemma adds a reusable, inspectable applicability condition and explicit shared proof identity. An economic advantage over the strongest fresh solver has not been established.

[Timing receipts](results/timing.json) include training, failed attempts, graph publication, cold reads and independent checking. Control timings are nested within controls.json and must not be added twice. The policy utility table charges the simulator's paid checks and subsequent uses. CPU time, model construction and the prior polynomial search have no declared exchange rate into utility. No full lifetime return is claimed.

## 016 · Independent transfer remains open

The consumer source review and previous engineering fixtures are separate. No independent Zero, Maths or QLM confirmation was run for these learned rules. Keep INVENT-CONTROL-032 open too. Suggested consumer checks are in the [prior transfer protocol](../preserve/TRANSFER.md).

## Reproduction

Run `bash run.sh` in this directory with Python 3.12, the locked offline Rust 1.88 toolchain and Lean 4.37.1. Set LEAN to the local executable if needed. The script checks the prior sources, runs regression tests, writes to a fresh directory and checks 13 deterministic output hashes. Timings and local paths are excluded. The Lean file also checks independently with `lean results/Explain.lean` using the same toolchain. No external packages are required by Lean.

See [release review](REVIEW.md) and [Zero audit](ZERO-AUDIT.md) for the engineering work. All proofs and policy experiments stay outside the candidate API.
