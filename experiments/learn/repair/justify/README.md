# INVENT-REPAIR-033–048 · Learning when a correction is sufficient

**The learner recovered every immediate win pattern from eventual results.** On 2,048 generated Connect Four endgames, its independently checked conditions changed 438 moves, added 242 guaranteed victories and lost none. They selected exactly the same moves as the supplied tactical control. A model can find this rule without a tactical label when the observer supplies coordinates relative to a legal move.

The strongest evidence concerns the **scope of each condition**. Removing any one of the 39 required observations exposed a legal position where the broader condition failed. Keeping the 13 most supported proposals also worked, once the answer count was known. These tests establish no unique playing advantage for a verifier or for learned ordering.

[Primary protocol](PROTOCOL.md) · [Secondary comparisons](FOLLOWUP.md) · [Game results](results/game.json) · [Findings and counterexamples](results/assess.json) · [Seven revisions](results/history.json)

## 033–037 and 045 · What the learner was given

The public Zero rules generate nonterminal positions after 36 moves with at least two legal choices. We reject reflected repeats. We reproduced and excluded the prior 3,072 positions, then took 6,144 for acquisition, 1,024 for challenge and 2,048 for scoring. Positions may share ancestors. The roots come from one deterministic generator. The first player makes one decision and continues centre first. The adversary may choose any legal reply at every turn. A guaranteed win means the first player wins against **every** such sequence under that continuation. These are lab results. Neither competitive play nor independent Zero deployment has been qualified.

The observation adapter supplies the landing square, identity of each occupying side and horizontal and vertical displacement of every occupied square from the landing. The learner receives only shuffled categorical IDs and one bit per offered action. Of 16,368 actions, 7,361 eventually guarantee a win. It sees no outcome timing, directions, terminal flag, target move, four-in-a-row test or minimax value. All board adjudication is offline. [Observation adapter](study.py) · [Rust induction](../src/bin/conditions.rs) · [Public environment adapter](prepare.sh)

Search tests conjunctions of one through four observed facts. A nomination requires support at least 32 and no training failure. Exclude supersets of shorter pure conjunctions. Keep up to 128 proposals per length in support order. The fourth length hits its two-million probe cap. Neither the fit nor the choice to grant a rule uses the scoring cohort.

| Observation | Count |
|---|---:|
| Pure singles or pairs | 0 |
| Pure triples | 41 |
| Pure quadruples | 222 |
| Quadruples already covered by a shorter condition | 165 |
| Nominated | 98 |
| Independently sufficient | 13 |
| Defeated by a challenge action | 43 |
| Unresolved | 42 |

The [external verifier](verifier.py) checks that the required friendly cells alone contain no winning line, then that they do contain one after placing the piece. Every required cell must coexist in a legal positive witness. On a legal nonterminal board, additional occupied cells cannot remove this completed friendly line. Every other action remains under the incumbent unless a certified move exists. A second Python traversal independently recomputed all 5,492 legal scoring outcomes and checked the Rust scorer. No opponent search, continuation simulations, verifier search or teacher calls enter the move selector.

For example, a learned clause requires friendly pieces at offsets (−2, 0), (−1, 0) and (+1, 0). It covers a gap between separated groups. The 13 clauses exhaust the possible roles of a legal landing in four adjacent friendly squares. There are four horizontal roles, four on each diagonal and one vertical role because gravity precludes an occupied cell immediately above the landing. This completeness check runs after nomination. Longer forced wins remain outside the certificate. Each one-literal deletion has a losing or drawing challenge witness. That establishes irredundancy of each clause in this test, without implying every clause changes the final win count.

## 038–042 · Reuse, composition and fallback

A pair of observations recurring in several proposals becomes a native conjunction. Each longer clause references its most frequent pair. The 13 accepted clauses use 11 distinct pairs. Withdrawing one of the two shared pairs in a diagnostic replay affects both consumers and costs two wins in one case and three in the other. This is supplied common-subexpression sharing. The learner did not invent the conjunction operator.

Each certified action terminates in a win, so their union is safe under any priority among matching legal moves. We use the supplied centre-first priority. All 13 lose their certificate when the required length changes to five. An expired justification leaves the new outcome open.

| One decision per new position | Guaranteed wins | Gained | Lost |
|---|---:|---:|---:|
| Frozen incumbent | 1,433 | 0 | 0 |
| Centre first | 1,303 | 71 | 201 |
| Additional direct training | 1,457 | 45 | 21 |
| All empirical proposals | 1,667 | 234 | 0 |
| Remove only known counterexamples | 1,671 | 238 | 0 |
| First certified clause | 1,538 | 105 | 0 |
| First two | 1,572 | 139 | 0 |
| All certified | **1,675** | **242** | **0** |
| Top 13 by support in hindsight | 1,675 | 242 | 0 |
| Supplied immediate win control | 1,675 | 242 | 0 |

The first 13 support-ranked proposals are precisely the certified set. The checker supplies a stopping criterion without being told the count. Replacing the fallback with centre first would have destroyed 97 incumbent wins on the challenge cohort when assessed alone. We therefore retained the incumbent under a supplied protection requirement. The two fallback choices and priority were supplied. Open-ended fallback invention remains untested. The exploratory retrained depth-four selector saw the same 6,144 roots and eventual labels, using absolute board features and a direct move objective. This comparison changes both representation and learner.

On the original exposed 1,024 positions the new policy also reproduced 848 wins with 160 gains, no loss and 235 changes. On 12,456 legal actions in 2,047 distinct earlier prefixes of the new games, it matched all 1,517 positives and all negatives. Prefixes test different board densities within the same trajectories.

### How much did the coordinate system contribute?

[Post-fit controls](results/controls.json) · [Runner](controls.py)

Renumbering the observations again recovered the same 13 patterns among 41 nominations. The capped fourth layer depends on enumeration order. Shuffling eventual outcomes within each board produced zero nominations. With absolute occupancy and an explicit landing, 28 certified placements emerged among 133 proposals. Those placements found only 663 of 2,253 immediately winning actions and gained 67 victories. Translating the certified placements **by hand** yielded all 13 patterns and all 2,253 actions, restoring the 242 gains. That test supplies the abstraction. Discovering when to change coordinates remains open.

## 043–044 · History, withdrawal and cost

[Native builder and reader](../src/bin/obligations.rs) · [Cold execution](cold.py) · [Costs](results/cost.json)

The Core ordered2 graph retains 98 findings, shared operands, positive moves, ordered move histories, disproofs and deletion evidence. Each version refers to its predecessor, checker, priority, scope, fallback and protection obligation. The obligation identifies earlier accepted revisions, required conditions, zero relaxation, the original policy, assessment evidence and the search, teacher and clause limits. The cold reader reconstructs the historical union and checks it against the stored requirements. Native trials have no deployment or promotion grant. An independent process with just the two model databases, binaries, observer code and unlabelled histories reproduced all 14,336 decisions across seven revisions. Fits, counterfactual scores and indexes were absent from its inputs.

| Revision | Wins | Missing conditions | Finding |
|---|---:|---:|---|
| 1–4 | 1,433 → 1,538 → 1,572 → 1,675 | 0 | Monotone additions |
| 5 | 1,565 | 2 | Shadow withdrawal |
| 6 | 1,597 | 1 | Gains 32, loses 0 against revision 5, still loses 78 against revision 4 |
| 7 | 1,675 | 0 | Exact restoration |

This structural obligation deliberately requires the earlier findings themselves. It can withhold a genuinely equivalent substitute. It does not prove behavioural loss merely from a missing reference. Independent game outcomes measure the loss separately. Subsequent acquisition preservation requires another experiment. Native source pins and concrete witnesses let a client audit these decisions. Complete teaching data and aggregate score tables are external evidence. The research harness trusts the builder, generator and declared assessment procedure. It does not establish independent production authorisation.

Search spent 3,659,822 prefix probes and processed 617,491,594 64-row mask blocks including failures. Both offline scorers together in the Rust generator visited 535,180 states for 12,288 roots including the excluded prefix. The second traversal, challenge, historical interventions, duplicate controls and process overhead are charged in wall times. The seven-version graph occupied 1,802,240 bytes plus 167,936 for the existing fallback. The cold evaluator used 194,943 literal comparisons over all seven versions plus 6,779 fallback tests shared across versions.

| Reconstruction probes available | Eventual certified rules already encountered | Wins if immediately available |
|---|---:|---:|
| 100,000 | 1 | 1,451 |
| 500,000 | 4 | 1,521 |
| 1,000,000 | 11 | 1,638 |
| 1,600,000 | 13 | 1,675 |

The last hit came at probe 1,269,981. This optimistic reconstruction diagnostic ignores sorting, validation and publication latency. The actual miner releases its batch only after search. A retained verified graph needs zero new probes, plus read and checking costs. One local run measured 31 ms to reopen and inspect the seven versions and 299 ms to reconstruct and replay all decisions. These times include subprocess overhead and vary. Search probes, machine times and the Maths study's visits have different units. No lifetime break-even or unique economic advantage is established.

## 046–048 · Consumer boundaries and transfer

[Arithmetic](results/maths.json) · [Lexical](results/lexical.json) · [Transfer](results/transport.json) · [Consumer code](transfer.py)

**Checked arithmetic.** Compare (ab)c with a(bc) for signed eight-bit intermediate and final results over all 32,768 triples in [−16,15]³. Train on 8,192 assignments using signs and operand bit lengths. Two independent range checks agree on every assignment. Either implementation alone returns 10,488 answers, exchanging 161 gains for 161 losses. Of 39 conditions for right association, 24 passed exhaustive verification across 1,277,952 candidate-input checks. Their union selected 6,578 defined answers and preserved every original success with 159 gains. The raw proposals also gained 159 but included 43 failed invocations. At seven bits, eight accepted conditions became unsound with 884 invalid uses. Exhaustive verification includes training cases and gives a finite guarantee only on this cube. A simple try-both control can recover all 161 at additional execution cost.

**Opaque lexical development exchange.** The same miner used supplied arm and seven attributes, 3,401 offers in eight teaching stories, training gain ≥ 0, support ≥ 8. We ranked by maximum training gain rate, abstaining at zero. Predictions were frozen before joining the separate scores for 1,702 offers in 160 events from four other exposed stories. Of 181 candidates, 55 included positive evidence and 53 encountered harm in the check set. Across both sets 42 identical visible feature tuples exhibited both signs. The shadow policy selected 144 offers with five gains, thirteen losses and 126 ties. No deterministic certificate was available. No grants. No text or evaluation traces are copied into this archive.

**Unrefitted reviewer transfer, exploratory.** A depth-four selector fit on the other environment predicts checker passage from length and two bins of absolute and relative support. Give priority to predicted passes then support, testing one quarter rounded up. With a game-trained selector, nine of ten arithmetic reviews passed. In reverse, 13 of 25 passed with **zero positive recommendations** from the arithmetic selector. Simple support and shortest-first with support ties matched both results. Random expectation was 6.15 and 3.32. These are two dependent proposal libraries. No learned transfer advantage. All consumer studies were operated here from the Learn side. Independent owner qualification remains open.

## Fresh explanatory objectives

[Results](results/objectives.json) · [Objective generator and selector](objectives.py) · [Earlier repeated targets](../strategy/results/values.json)

The previous 447 against 191 used a visible key for one of eight recurring goals. We separately tested selection without that key. Open the prior proof graph, combine its intermediates with fresh depth-two expressions and verify the 40 parents. Enumerate all one-step destinations outside the library. Shuffle the 68 distinct trees and train on 34. Rename the leaves of the other 34 and their parents. Every pair gets only structural comparisons. The selector chooses at most one parent. All proposed derivations must pass the immutable rewrite checker.

| Selection | Solved out of 34 | Primitive attempts on test |
|---|---:|---:|
| Training-best fixed | 1 | 235 |
| Uniform expectation | 2 | — |
| Best fixed in hindsight | 5 | — |
| Learned pair judgement | 17 | 172 |
| Minimum subtree multiset difference | 28 | 102 |
| Reverse index of all one-step rewrites | 34 | 270 once, then 34 lookups |

The learned selector incurred 5,138 decision tests plus 1,360 candidate feature comparisons. Parent construction took 63 expansions and task generation another 270. Each selected parent may try all single rewrites. Full enumeration without reuse would have 9,180 outgoing steps. This study changes the selector and objective as well as removing familiar targets. These are new syntactic goals within one equivalence family. The result favours simple structural comparison at this horizon.

## Reproduction and release boundary

Run `bash run.sh` here with Python 3.12, Rust 1.88.0, cached locked dependencies, public Zero game source and the two earlier local Learn archives. Set GAME, ARCHIVE, EXPLAIN and LEX to override the paths in the scripts. LEX must point to the authorised small opaque development exchange and its SHA256SUMS. The script uses a disposable working directory printed on the first line. It checks source digests, block boundaries, conflicting labels, stale semantics and strategy tests and reproduces nine deterministic result files byte for byte. Timing and physical storage measurements are separate. [Machine receipts](results/) are projections and evidence, never the live model.

In the standalone archive, from its root, the following runs historical prediction with no training set, scoring data or search structures. Each input is a legal 36-move trace in zero-based columns. It returns all seven shadow choices in revision order.

```sh
printf '["026435301232231304512200645053655141"]' | python3 -B experiments/learn/repair/justify/cold.py bin graphs
bin/obligations read graphs/conditions.db
```

The production alpha source and API were unchanged. A separate locked offline Rust 1.88 release test of crates/knotrail-learn passed 31 tests. Resource ceilings, power-failure evidence and production-consumer qualification remain separate engineering gates. No publishing or deployment.

The next discriminating test should supply only absolute cells and a legal placement. Let the learner choose whether to change its reference frame, charge the cost of discovering and checking that choice, and compare against a supplied translation on new board shapes. Preserve the contrary linguistic and cross-domain results as controls.
