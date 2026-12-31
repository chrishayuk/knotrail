# INVENT-001 · Constructing the missing computation

31 December 2026 · BENCH-061–076 development study · Local research only

**A finite synthesiser acquired three executable definitions in succession.** A failed search opened a larger grammar with bounded repetition. A learned product became an operand of a learned power function. That function then enabled a bivariate polynomial. Disabling promotion prevented the later discoveries at the same expression bounds and preserved execution on the archived graph.

Learn's separate contextual authority study transferred an evaluation procedure across several consumer fixtures. The resulting control law did not qualify. Keep the synthesiser, question policies and authority rules experimental.

## What is supplied

* The experiment supplies an ordered curriculum, candidate grammar, teacher, investigation domain, qualification cases, acceptance gate and promotion schedule. Each lesson is just an integer pair and an integer target. The synthesis executable has no task name, multiplication primitive, power primitive or polynomial evaluator. The [independent harness](chain.py) has those answers.
* The smaller grammar enumerates x, y, constants 0 through 3, ordered expression trees with at most three binary calls, and a separate equality conditional with leaf operands. Binary calls are addition, subtraction, equality returning 0 or 1, and already promoted operations. On failure the harness also permits a bounded fold. It enumerates count and seed leaves, one binary update over available leaves, accumulator or loop index, and an optional first-iteration override. No general recursive grammar is inferred. The loop form itself is a strong supplied prior.
* A candidate must match all lessons and execute throughout an unlabelled 7 by 7 input grid. Incomplete candidates are counted and excluded. Group candidates by complete response vector on this grid. Ask the question separating most pairs of distinct vectors. Once only one vector remains, select the first total fitting syntax in enumeration order. This is finite agreement. There is no proof of equivalence outside the grid. Unavailable answers are kept separate from wrong values.
* The research [Rust search](../derive/src/bin/invent/search.rs) enumerates executable terms afresh each pass. [Core's ordered graph](../derive/src/bin/invent/language.rs) stores the terms, ordered operands, actual references to prior definitions, promotion flag and individual lessons by definition and occurrence ID. Core's compute session compiles the saved terms in dependency order. A small Rust interpreter evaluates the resulting terms with checked signed 64-bit arithmetic. Each read uses public Learn replay and checks the stored lessons. The research harness supplies investigation and promotion control. The released library does not own this algorithm.

## Three generations

| Target | Initial lessons | Distinct predictions remaining | Additional questions | Off-grid qualification |
|---|---:|---|---|---:|
| Product | 4 | 9 → 3 → 2 → 1 | (0,0), (0,1), (1,0) | 256/256 |
| Power | 4 | 5 → 1 | (4,0) | 24/24 |
| Sum of cubes | 4 | 1 | None | 100/100 |

The product lessons were exactly (2,2,4), (3,2,6), (4,3,12), (5,4,20). No match among 180,258 smaller candidates. The expanded grammar tested 228,642 candidates per pass. Twenty-eight matched initially. The selected program starts at x, repeats x times, sets the first accumulator to y and adds y on later iterations. A separate small grammar with only 0 and 1 and no first-iteration exception recovered the simpler zero-seeded repeated addition directly. That executable also passed 256/256, using 11,904 interpreter visits versus 26,240. Extra expressiveness increased investigation and execution costs here.

An exhaustive planning diagnostic over the nine signatures resolved the product with (0,4) and (4,0). This pair also separates all nine without feedback. Adaptive optimal spend over all nine possible worlds was 14 probes total. The three-query greedy run was suboptimal. Random among separating probes needed two questions in 13/16 runs and three in the remainder. Unrestricted random got no complete identification in 16 three-query trials. Full grid evaluation retained one signature.

Power starts at 1 and applies the acquired product to x and the accumulator y times. Before promotion the product could execute but no power candidate fit. After promotion, 14 candidates matched the initial labels and seven failed totality. The remaining five signatures became one after 4 raised to zero. The expanded search tested 487,590 syntax candidates per pass.

For the first polynomial tried, x³ + xy, the synthesiser could instead construct x·(y + x·x) using product alone. That shortcut is retained as a control. We then chose x³ + y³ to test dependence on a power call. At the three-call bound there were zero matches with only product promoted. After promoting power, two orderings of the two cubes and their sum fitted among 822,282 candidates. Removing constants 2 and 3 blocked this polynomial. A polynomial without the supplied exponent constant, or a larger expression budget, is a different test. The examples do not establish arbitrary polynomial learning.

The harness checks each new operation and all earlier ones before promoting the next ingredient. Off-grid inputs are products of ranges [7,22]², [2,7] × [7,10], and [7,16]² respectively. The tests are development checks. The second polynomial was chosen after inspecting the shortcut. No claim of sealed confirmation.

After both prior definitions lost promotion, all three still executed identically across 107 additional cases per definition outside the grid. These partially overlap the qualification sets. Restoring promotion reproduced graph content at a different commit. Stale mutation was refused. Loops allow 0 through 128 iterations, with 100,000 term visits per query. Negative and oversized repeat counts abstain, as shown by (−2,3) and (129,2). A negative second operand (2,−3) worked. [Complete search, lesson and intervention receipts](results/chain.json).

## Campaign map and controls

| Bench | Test and scope |
|---|---|
| 061 | Exhaust the small vocabulary before adding fold candidates. Failure is relative to these bounds |
| 062 | Count surviving response vectors and retain the prior [164 omitted-rule controls](../inquiry/README.md). Agreement can be false |
| 063 | Use independent off-grid labels and invalid-count controls. The archived broader challenger catches all omitted rows but misses isolated exceptions |
| 064 | Contradictory versus separating Zero observations replay through the frozen attribute worker. Candidate attributes are supplied |
| 065 | Construct repeated addition, power and a sum by composition |
| 066 | Synthesize seed, counter, intermediate accumulator update and argument order within a supplied repetition frame |
| 067 | Preserve alternative product syntax and the first polynomial shortcut. Multiple derivations can carry different costs |
| 068 | A simulated discrepancy has two candidate causes, transient error or persistent change. With a reliable second read 24/24 were resolved. Removing every distinguishing permission elicited 24/24 abstentions. This tests a supplied pair of causes |
| 069 | A contextual exception on the private Zero development cell and competing noisy lexical offers, described below |
| 070 | Plan two and three steps ahead under a remaining budget. Check Rust decisions against a separate Python diagnostic |
| 071 | Estimate whether another investigation is worthwhile from paired net benefit. Learn a stopping permission on development groups |
| 072 | Reuse the prior [CONTEXT](../derive/CONTEXT.md) and [corrected grouping](../campaign/README.md) controls. Reconsider tied groupings after crossed evidence and withdraw a necessary use. The INVENT run adds the Zero replay. No new precedence grammar |
| 073 | Reopen historical pins, disable promotion and verify earlier capabilities and exact content restoration |
| 074 | Re-enable discovery independently from continued execution. Search without each needed promoted definition |
| 075 | Three successive native acquisitions at increasing functional depth. The curriculum and when to promote are externally given |
| 076 | Independent Maths planning, Zero and QLM development assessments. No cross-domain qualification for the full arithmetic synthesiser or a universal authority law |

### Planning, stopping and retention

The [Rust planner](../derive/src/bin/learn-plan.rs) maximises the count of singleton row identities under the declared depth and budget, then minimises total spend over uniform surviving IDs, then chooses the earliest probe. Stop with no spend if no singleton is reachable. An optional fallback splits pairs per cost instead. Singleton identity is stricter than reproducing the entire behaviour of duplicate rows. A planner with depth 2 or 3 replans from each observed prefix.

Maths supplied 32 source panels. Exact continuation after each possible first action visited 2,903 memo states. The inherited control uses absolute column position. The learned arm estimates downstream success by partition size, number of outcomes, largest branch and relative price with progressively coarser fallback. Neither uses target labels.

* The BENCH-060 budget 9 regression gives 8/8 with probes 1 and 10 under depth 2, total cost 72 across worlds. Greedy gives 0/8. At eight units even exact search cannot identify a singleton.
* On all 24 orderings of three raw binary questions and a majority question, greedy and depth 2 achieve 168/192. Depth 3 and exact achieve 192/192. The inherited and learned controls each achieve 144/192. First partitions can be identical while subsequent affordable splits differ. [Planner receipts](results/planning.json).
* Independent Maths reported 715/768 for depth 3 and exact versus 648 greedy on its separate capped panel. Three greedy successes were lost despite a tied alternative preserving them. This is a producer report outside this replay. Preserving incumbent successes deserves an explicit tie objective.
* The stopping toy gives a supplied price and paired benefit for one extra probe. A context chosen by group-held-out benefit earns 24 units with 48 investigations. Pooled earns 12 with 96, random earns 6 with 48, the best fixed field also earns 24 and hindsight earns 27. This learns a one-step permission in a controlled setting.

### Contextual computational authority

[The common experimental worker](../derive/src/bin/authority.rs) takes ordered offers, direct evidence groups and observed incremental utility against an incumbent. Score all single or paired categorical attributes plus the empty set by summed leave-one-group-out gain. Within each matching producer pin, permission and arm, average the gains for that projection. An event grants authority only to a unique positive maximum. Ties within 1e−12 withhold. Keep all highest-scoring projections of minimum cardinality. Require their choices to agree. Missing estimates do not vote. Neutral outcomes count. Base scores are diagnostics. The model assesses conditional mean gain without probability calibration, smoothing, support floors or uncertainty intervals.

The input ordering binds events and offer IDs. The worker retains every offer in Core with selected projections, then reopens and recomputes the fit. It sees only supplied group IDs. An upstream policy trained on an excluded group's outcomes can leak information. The consumer must isolate its full training ancestry. Unknown producer or permission scopes are unsupported. The worker does not infer equal answers from equal scores.

* A twin-attribute control withholds when two tied projections disagree. Two distinct equal-gain offers also withhold. Removing one releases only the affected event. Restoring the offer restores the complete original reply.
* On two Zero development fixtures, exact consistency abstains on a duplicate with opposite evidence. The deliberately selected distance distinction reproduces projection s and values 16 and 13. Including 22 neutral cases on that 29-game exploratory sample gives the supplied split +2 grouped points versus 0 pooled. The split was chosen with hindsight. [Controls](results/controls.json).
* On four exposed QLM lexical check stories, after eight development stories, the contextual worker selects the pooled projection. Both invoke 149/160, gaining three correct answers and losing five against the equal mixture. Excluding one chosen offer leaves all 159 sibling events unchanged. Restoration is exact. A fixed arm reaches +2 in hindsight and a per-event oracle +41. No lexical improvement is established. [Receipts](results/lexical.json).
* Independent Zero and Foundation assessments also failed to establish transferable benefit. Their evaluation panels remain with their owners. Do not tune on the reported outcomes. A shared interface has value even when its policy fails.

### Independent handoffs

The following results come from the participating research teams. They are separate from the frozen local regression outputs.

* Maths independently ran the INVENT worker with three different product lessons and a 0–5 pool. It learned x²y and xy² in separate histories. Without promotion, neither target had a fitting candidate among 228,642. Promotion yielded 156 fitting straight programs per target, one signature each, with two calls to definition 1. Both scored 68/68 on the independent development cases. Withdrawing promotion restored zero matches. Re-enabling it restored the exact search. These tests reuse the supplied grammar.
* Tokenisation independently applied the frozen Rust authority worker after 409,488 calibration offers on 180 stories. Across 5,600 exposed development positions, the equal and pooled controls scored 1,438, Learn 1,490 and the existing ranker 1,497. The net 52 versus equal included 162 gains and 110 losses. No confirmation or superiority claim.
* Zero independently reproduced all 24 training fits, scoped grants, direct held-group comparisons and cold predictions. Gains on fresh openings were inconclusive. Training-group exclusions alone cannot remove dependencies in a fitted continuation. Keep the separate evaluation panels private.

Keep knowledge states, qualification scope, intervention identity, evidence costs, continuation and distinguishing-probe contracts under release review. No production policy admission follows from these results.

## In-process cost

The [research index](../derive/src/lib.rs) precomputes bitsets by probe and outcome, intersects observed responses and ranks affordable splits by exact integer cross-products. It handles variable prices and unavailable probes. Rebuild on panel changes. The caller owns permission, evidence and remaining budget. Only next-probe selection is accelerated.

The [timing sample](results/timing.json) covers the same 82 worlds and 610 steps including stops as the earlier 528-query trial. Separate medians of nine runs were 77.779 ms to decode the repeated panels in Rust, 6.597 ms to assess and build full receipts, and 1.340 ms to encode. Index construction took 0.046 ms and decision plus update took 0.447 ms. All choices matched. Another 160 mixed-price panels include 64-bit boundaries and multi-valued outcomes. The previous 317 ms end-to-end sample also paid for Python, pipes and repeated panel submission. These measurements do not isolate every cost and cannot establish a production speedup.

## Reproduction and provenance

Use Rust 1.88.0, Python 3.12 and locked dependencies cached for the experimental manifests. From the archive root run the following.

```sh
experiments/learn/invent/check.sh
experiments/learn/inquiry/check.sh
```

The first command checks new executions and exact deterministic receipts. The second reruns predecessor controls. Timings are diagnostic. The fixtures include only local development material from the participating teams. No public release, consumer migration, model update or evaluation-data publication is authorised by this experiment.

[Worker contracts and example commands](PROTOCOL.md)
