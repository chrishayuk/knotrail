# INVENT-REPAIR-001–016 | What can a counterexample teach?

[Pre-fit protocol](PROTOCOL.md) · [Lean export](results/Repair.lean) · [Exact arithmetic cross-check](results/reference.json) · [Policy trials](results/guards.json) · [Consumer review](REVIEW.md)

**A failed checked computation was repaired by stopping a previously acquired proof one step early. A second failure required a different association.** Each of the resulting three implementations has inputs that neither other implementation can answer. In the separate policy study, a counterexample to the first learned repair led to another guard that survived the changed timing contract.

These are local, bounded development results. The learner gets the operations, the possibility of guards and checked retries, search order, success conditions and limits. The study explicitly supplies the repair tasks. It neither learns its own objectives nor autonomously decides to expand its budget. The learned rule has no deployment grant.

## 001–004 · Localising failed obligations

The [replay](policy.py) regenerates all 455 legal edits and uses the frozen finite input diagram with onset 12 and ordinary support. Every edit lost an individual incumbent recovery or completed child. The runner then executes both trees on [one distinguishing tape per edit](results/witnesses.json). Among the one- and two-clock reversions, 376 of 455 tapes admitted a legal single restoration. Reversing just the first divergence sufficed on 253. The remaining 79 needed both changes reversed within that class. These counts depend on the selected witnesses. Removing one observed failure does not certify a whole policy.

For synthesis the six prior population winners have a common first and second read. They supply clocks to a small graph grammar. Equal clocks run once. At differing final clocks each use may be enabled by one of twelve tests including constants, either initial observation, either lesson flag and current activity or their complements. The product gives 144 candidate pairs. Rules can withhold, substitute or retain both reads. This is a supplied language of edits.

[Enumerative CEGIS](src/search.rs) proposes a pair consistent with known examples, asks the exhaustive verifier for a counterexample, adds that tape and continues. A required three-bit opportunity at the challenger's all-weak final clock must produce a child. On **every** 64-bit tape the proposed machine must preserve every successful incumbent use on its original tick, retain both earned lesson flags and respect the cap. It need not retain failed uses, every observation, or the incumbent's exact cost. The verifier merges only identical joint states at a fixed tick. A second implementation checks the emitted solutions and replays 1,427 distinct refutations, including cap failures. No sampled estimate is used for authorisation.

## 005–008, 013–015 · What transferred?

The first four-check task took 19 proposed pairs, three verifier calls and two counterexamples. The accepted rule keeps the incumbent and adds the other read when the even lesson is absent. The source graph stores both conditions, their input-role edges, ordered source policies, contract and refuting tapes. Suppressing the second predicate prevents reconstruction. Cold restoration reproduces the result.

The transfer set crosses the six proposals with time shifts of 0, 4, 8 and 12 ticks earlier, withholding the one teaching combination. Port order alternates. These 23 variations are related controls. They do not represent independent new domains.

| Cap four, 23 transfer tasks | Solved | Candidate proposals | Tape ticks | Verifier calls | Joint transitions |
|---|---:|---:|---:|---:|---:|
| Fresh enumeration with goal only | 23 | 1,097 | 90,971 | 566 | 212,458 |
| Fresh CEGIS | 23 | 1,097 | 114,073 | 77 | 53,128 |
| Remember physical slot order, then CEGIS | 23 | 899 | 88,274 | 45 | 43,070 |
| Remember role order, then CEGIS | 23 | 23 | 1,472 | 23 | 33,106 |
| Reapply the role-bound rule | 23 | 23 | 1,472 | 23 | 33,106 |
| Fresh inactive-only insertion | 23 | 23 | 1,472 | 23 | 35,434 |

Ordering and reapplication use the same first proposed rule and verifier. Ordering can continue after a rejection. The fast control uses the earlier EXPLAIN intervention supplied by the experimenter. CEGIS spends more ticks checking examples while saving exhaustive work. For the three-check cap the full grammar failed on all 24 tasks. Two tapes agree at both early checks and require distinct final reads. A failed single inherited proposal alone cannot establish impossibility.

**A counterexample to the repair itself.** In a post-fit stress test the challenger can check at 37, adjacent to 36, outside the four-tick grid. With useful evidence only at 36 and 37, the inherited rule consumes tick 37 as a read. The incumbent uses it successfully. Reintroducing that tape into CEGIS finds the inactive-only rule after 23 proposals and two exhaustive calls. It restores the use and passes exhaustive checking. Fresh CEGIS obtains the same answer at the same work. Combining two individually safe optional reads at 52 and 56 also violates the shared four-check cap on an all-zero tape. [Stress and expected utility](results/stress.json).

On the original source distribution the first valid rule yields 114.537 utility against 96.679 for the original and 122.612 for the earlier inactive-only guard. Both repairs acquire 50.55% of late children. The primary objective here was satisfying the obligations. Selecting the first valid repair leaves measurable utility on the table.

## 009–012 · An executable parent, an acquired lemma and a new repair

1. The unchanged INVENT-001 worker reacquires doubling on a fresh database. The initial twelve lessons leave alternatives. The worker asks for (0, −2), receives zero and selects addition of the first operand to itself. A supplied four-label signed equality problem then has zero matching expressions without promotion, eight with it, zero after withdrawal and eight after restoration. The child computes twice the equality bit minus one. Existing execution remains exact on 289 pairs from 30 through 46 at every pin. This adapts the independent Maths UNIFY-011 design. The grid includes 17 equal pairs. [Producer calls and pins](results/signed.json).
2. The checked problem consumes the signed answer as c in ((ab)c)+((ab)d). The old machine evaluates each primitive in signed eight-bit arithmetic, left subtree first. A failed operation costs one and refuses that arm. The contract preserves every old defined result, allows recovery on formerly undefined inputs and requires refusal outside the final mathematical range. This is a definedness extension. A contract requiring identical traps would reject it.
3. The independent EXPLAIN graph supplies an integer derivation with four steps. Retrying its final expression after the old evaluation fails still misses four representable results on the first grid. At (1, −16, 1, −8) it tries to form 128. The search walks backwards over proof prefixes. The three-step intermediate a(b(d+c)) returns 112 and closes that panel. Replacing the old tree outright would lose 16 previously answered inputs.
4. Adding boundary operands exposes (−1, −128, −1, 0). The original product and first retry both try to form 128. No single retry from 193 distinct expressions within four primitive rewrites closes that wider panel. Keeping the first repair and synthesising another finds ((c+d)a)b on candidate 42. It returns −128. The study supplies the opportunity to extend after failure. [Searches, failures and results](results/arithmetic.json).

The proof branch retains three separate Try edges, the new operands and formula trees, an actual reference to each of the first three prior proof steps, and the second derivation. Each retry records its motivating input. A missing proof or changed producer pin is refused. The archived procedure reopens the original proof head unchanged. The supplied driver also feeds all 289 produced signs through four contexts each and compares 1,156 native answers and work counts with an independent evaluator. Only two distinct signs occur.

The frozen rewrite kernel checks both paths. Lean 4.37.1 checks the two generic integer derivations and two concrete checked counterexamples. An altered conclusion is rejected. [Lean's axiom report](results/lean.txt) lists propext for the integer paths and no axioms for the concrete witnesses. The exhaustive machine result below comes from Rust. Lean does not verify the entire runner or all machine inputs.

## 013–016 · Transfer, interference and cost

The development grids use a,b,d from {−16, −8, −1, 0, 1, 8, 16}, then add −128 and 127. A further overlapping stress grid runs −30 through 30. Both signs occur. After observing the wider grid we added full enumeration and an independently written widened-arithmetic cross-check. These are post-fit diagnostics.

| Checked set | Representable | Old answers | With first retry | With both |
|---|---:|---:|---:|---:|
| Initial | 450 | 406 | 450 | 450 |
| Wider | 652 | 556 | 651 | 652 |
| Stress | 45,130 | 37,982 | 45,126 | 45,130 |
| All signed bytes for a,b,d and both signs for c | 424,098 | 294,012 | 424,084 | 424,098 |

Over 33,554,432 tuples all 33,130,334 out-of-range results were refused. The [native evaluator](src/bin/arithmetic.rs) replayed each individual withdrawal and restoration. Removing the original lost **1,025** answers. Removing either retry lost **14**. The [independent verifier](src/bin/reference.rs) reproduces those exclusive counts and the whole cost distribution. Every arm contributes information about which operation ordering will fit. This does not establish that three arms are minimal outside the tested set.

The original uses 38,566,512 primitive attempts across the full domain. Both repairs together with the original use 173,764,974. At most nine attempts yield any successful result and eleven may be needed to refuse. Reversing the order saves 480,486 attempts but loses 1,025 old successes at fuel five. Even at unlimited fuel, simply widening arithmetic is a strong solution if the external contract permits it. Here only checked Int8 operations were legal.

| Initial retry search | Proposed derivations | Checked operation attempts |
|---|---:|---:|
| Fresh breadth-first CEGIS | 17 | 3,557 |
| Fresh factoring-first CEGIS | 9 | 3,547 |
| Remembered instruction prefixes | 2 | 5,626 |
| Bound lemma prefixes | 2 | 5,626 |

The prefix proof is selected after matching the repeated operands. A structurally inconsistent substitution is rejected. The sequence control uses the same instruction order on the matching target. Fresh factoring reaches a commuted sum with identical checked behaviour and the same follow-up search. This also explains why an optional two-proposal cap favours reuse on this instance. There is no demonstrated economic advantage over efficient fresh reasoning.

Costs cover candidate evaluation including failures. The arithmetic counts exclude generation, proof traversal and graph I/O. See [timings](results/times.json) for combined local phase times including subprocesses and diagnostics, and the signed producer log for search work including commit, replays and interventions. Terms, symbolic rewrites, visits, tape ticks and verifier transitions have distinct costs. A lifetime break-even and independent consumer transfer remain open under 016, along with EXPLAIN-016 and CONTROL-032. No production change, publication or general self-improvement claim.

## Reproduce

Run `bash run.sh` here with the locked offline Rust 1.88 toolchain, Python 3.12, and Lean 4.37.1. The two earlier private research archives under ~/chris-source/knotrail-learn-qualification provide the frozen INVENT binary and EXPLAIN graph. Override INVENT with the path to that macOS executable and EXPLAIN with the graph archive directory. The local handoff includes both and a replay script. All studies use fresh temporary copies. The runner checks four Rust tests and eight deterministic outputs. Timings and physical SQLite bytes are excluded from equality checks. See [graph acceptance review](REVIEW.md).
