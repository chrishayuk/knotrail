# INVEST-017–028 · Can a learner notice when evidence stops working?

**The timing of the last check determines which recoveries are observable.** In 80 paired follow-up histories the learned two-check schedule earned exactly the same returns whether the computation recovered late or never recovered. Delaying the second check restored 74/80 late recoveries at unchanged spend. It sacrificed value when recovery came sooner.

Research only. The [protocol](PROTOCOL.md) records the initial comparisons, an extraction correction before scoring, and the exploratory extension after the first results. [First pass](results.json) and [expanded run](expanded.json) preserve the same original score tables. Higher net values are better.

## Incumbent

For the earlier INVENT-010 synthetic schedule, keep the **frozen no-purchase selector** as the incumbent when primary observations already exist. The earlier [bridge receipts](../persistence/bridge.json) show 89,908 application calls versus 97,999 for compact fresh discovery, an 8.26% reduction. Generating the primary signs would add 71,664 calls. When those signs have to be generated, compact fresh remains cheaper. The experiment below reopens the original learned selector at pin 5175b2e6 and uses its first action without buying a second sign. We charge it for the primary source in the new setting.

## 017–020 · Three sellers

The evaluator generates a fresh binary target each step. Sellers are permuted once per episode. The policy sees posted bands and origin equivalence before choosing. Posted prices can distinguish sellers. Roles, hidden law, current readings, actual bills and labels are withheld. Fixed A, B and C take the respective seller's answer directly. B is also the simple rule of always taking the highest posted band in this generator.

Each panel has 48 histories × 96 opportunities. The eight panels are paired variations with the same 48 seeds. A starts at 97.5% accuracy, falls to 5%, then returns to 97.5% at step 65. B stays at 96%. C has 92% accuracy except for two eight-step disruptions at 15%. Base prices are 0.3, 1.8 and 0.4 with independent adjustments of −0.1, 0 or 0.1. A correct deployment earns 4, an error costs 8, and abstention has zero gross payoff. All purchases incur their actual charge. A paid audit receives a label without deployment. Other abstentions receive no label.

The learner compares 36 programmes on 60 separate teaching histories. It selects memory 24, a refresh interval of 16, no inversion and no pair purchases. Each previously unseen seller gets two paid audits. The learner updates from that episode's observed outcomes, using a symmetric one-success and one-failure prior and a moving history. Price predictions use previous invoices with one prior invoice at the posted band. Positive expected net is required outside audits. The supplied options allow inverting an apparently reversed signal and consulting a pair under conditional independence. Ties use enumeration order. Calibration covers 207,360 candidate opportunities. No estimate of CPU payback is implied.

| Held condition | Incumbent on A | Selected | Direct A | Direct B | Direct C | No refresh |
|---|---:|---:|---:|---:|---:|---:|
| Stable A | 7,080.6 | 11,042.9 | 15,644.6 | 7,917.6 | 5,077.3 | 11,849.6 |
| Decline and return | −1,587.4 | 3,746.4 | −1,731.4 | 7,917.6 | 5,077.3 | 3,948.6 |
| Persistent reversal | −10,115.4 | 3,183.6 | −18,915.4 | 7,917.6 | 5,077.3 | 2,304.4 |
| Pure noise | −5,903.4 | −1,198.1 | −10,575.4 | −17,450.4 | −11,146.7 | −424.2 |
| C copies A | −1,587.4 | 2,900.7 | −1,731.4 | 7,917.6 | −2,194.7 | 708.1 |
| C copies A 75% of the time | −1,625.2 | 3,320.4 | −1,453.2 | 8,210.2 | 442.1 | 791.8 |
| All prices rise by 2 at step 49 | −6,195.4 | 463.5 | −6,339.4 | 3,309.6 | 469.3 | 1,924.4 |

Choosing nothing always earns zero. The partial-copy generator uses one extra random draw, so the marginal laws match but its opportunities are not paired draw for draw with the other panels. Posted bands remain unchanged during the price shock.

* During decline and return, A was consulted on 582/960 initial opportunities, 61/960 fully reversed opportunities and 231/1,536 after recovery. This indicates suppression and partial resumption. The selected rule floors reliability at chance. It cannot explicitly classify reversal. An exploratory six-observation inversion control improved permanent reversal to 3,916.9 but inverted 134 times on pure noise.
* On noise the selected rule made no purchase on 3,453/4,608 opportunities. It still paid for 1,004 audits. It earned less than abstaining throughout. A reliable distinction between change and noise remains open.
* Allowing corroboration under the selected memory and refresh settings produced 1,995 pairs on decline and return, scoring 2,356.7. With a disclosed exact duplicate, excluding shared origins prevented 601 redundant pair purchases and improved net from 2,440.1 to 2,900.7. Hiding the shared origin restored the poorer result. The selected single-seller policy earned 2,900.7 in either case. The experiment tests supplied provenance. It cannot infer hidden dependence.
* A second source is chosen jointly before seeing the first. Sequential corroboration conditioned on the first reading remains untested.

## 021–024 · Escaping a feedback trap

The separate recovery experiment starts inactive. Skipping supplies no evidence. An audit costs one unit, gives up current execution, and reveals whether to reactivate on the next round. Deployment earns +4/−8 and continues only after positive feedback. A recovery requires a positive **subsequent deployment**. A positive audit alone is insufficient.

Rust learns two audit positions per horizon by replaying all time pairs on separate full-feedback teaching histories. It considered 3,308 schedules across six horizons with 8,869,008 simulated steps. Each horizon has 48 teaching examples. The exact-spend comparisons all make two purchases, even when already active. Uniform integrates every possible pair exactly. Periodic uses zero-based indices floor(n/3) and floor(2n/3). Historical executes every round and never pays for an audit. Passive inactivity earns zero. Alternatives with variable spending are reported separately.

The 48-step learner chose rounds 12 and 31. Discovery histories included delays shorter than 36 rounds, early returns, noise and persistent failure. The initial long-return challenge scored −176 and zero recoveries. After this result we tested a supplied reserve rule on fresh paired seeds. It kept round 12 and moved round 31 to round 43. No fitting was repeated on held outcomes.

| Follow-up, 80 streams each | Learned | Periodic | Uniform mean | Reserve | Learned recoveries | Reserve recoveries |
|---|---:|---:|---:|---:|---:|---:|
| Early return | 7,620 | 6,640 | 6,185.1 | 7,196 | 80 | 79 |
| Variable return | 4,488 | 4,472 | 3,284.2 | 3,428 | 67 | 75 |
| Late return | −184 | −184 | 400.6 | 1,080 | 0 | 74 |
| Never returns | −184 | −184 | −187.1 | −184 | 0 | 0 |
| Noise | −436 | −536 | −467.4 | −504 | 25 | 26 |

The late and never-return siblings have identical first 36 outcomes. Afterward the success probability in the late condition changes from 2.5% to 97%. Their learned-schedule totals matched exactly. A successful earlier audit could in principle sustain deployment through the change, so this is an empirical finding for these seeds. Reserve was chosen after the first experiment. It is a timing sensitivity check, with no autonomous discovery claim.

## Lexical regression

The permanent [fixture](fixtures/lexical.json) is derived from the exposed synthetic Lexical study f8bd484d. It contains 2,993 refusal occurrences across 273 stalled sequences and 29 distinct origin pins. There are 192 noise sequences and 81 structured sequences. The three changed branches reuse the same 24 stalled cases. Their totals must stay separate. Each refusal had a single weak late result, no established agreement, action X and no new observation. The extraction verifies the original worker pin, action, selected attributes, absence of feedback and retained arm. Eight streams acquired their arm after round one. All had one at the start of refusal.

The intervention follows the retained choice from the start of the stall. It never switches to another lexical candidate. A purchased assessment uses that choice's counterfactual late saving, pays an illustrative 1/8 bit and gives up both prediction windows. A late saving above two bits enables the next use. A deployment earns its actual early plus late score. Future measurements stay in the scorer. The blind interface reproduced both schedules on all 2,993 opportunities. This is an offline fixed-choice intervention on exposed traces. It does not retrain or reproduce the entire original controller after the intervention.

| Stalled suffix only, net bits | Learned | Periodic | Uniform | Historical use | Sequences with useful resumed deployment |
|---|---:|---:|---:|---:|---:|
| Persistent change | 1,079.2 | 2,062.1 | 1,530.2 | 3,188.3 | 8/24 |
| Temporary | −6.0 | −6.1 | 63.9 | 762.8 | 0/24 |
| Recurring | −6.7 | −6.9 | 121.2 | 1,780.4 | 0/24 |
| Stable | 388.3 | 303.5 | 303.5 | 503.0 | 1/9 |
| Noise | −48.0 | −48.0 | −48.0 | −168.8 | 0/192 |

A late observation may fail the two-bit reactivation test while the combined deployment payoff is positive. The trigger and the objective differ. Historical use benefitted from this distinction. Always skipping would avoid the entire noise charge.

## 025–027 · Prices, consequences and stopping

On decline and return, predicted charges totalled 3,242.0 versus 3,245.6 realised. Forecast net was 5,201.7 versus 3,746.4 realised. Under the price shock charges were 3,820.7 predicted and 5,660.5 realised. Aggregate agreement on price does not establish reliable intervention value.

On variable-return follow-up, the second audit gained 2,012 net against the same first check alone. On late return it lost 80, and on noise it lost 236. The exploratory stopping fit compared four first-result policies at the learned times. It retained both checks at horizons 48 and 64. On shorter streams it skipped the second after a positive first. It still bought both on all 192 lexical noise sequences. It does not infer that a long run of weak evidence means future checks should stop. These are downstream utility comparisons, separate from the single-step seller forecast.

## 028 · Transfer boundary

Frozen BENCH-060 response tables supply a second diagnostic. Treat each ordered pair of distinct row indices as possible programmes. Agreement on the next accessible column yields +4, disagreement −8, a check costs one, and abstention earns zero. Exclude inaccessible columns. This replaces the original question prices and order is supplied. No privileged truth row is read. Rows, orders and answers are highly dependent.

| Exposed response table | Ordered pairs | Learned | Early two | Periodic | Uniform | Never |
|---|---:|---:|---:|---:|---:|---:|
| Maths, 8 columns | 240 | −1,760 | −672 | −1,888 | −1,179.4 | 0 |
| Zero, 64 columns | 306 | 4,628 | 6,604 | 5,500 | 4,336.2 | 0 |
| Synthetic lexical, 10 columns | 56 | −144 | −296 | −272 | −176.2 | 0 |

These comparisons measure response agreement. They cannot establish mathematical correctness, game strength or language quality. Independent, prospective assessment by the consumers remains outstanding. No production policy qualifies.

## Reproduction

Use Rust 1.88, Python 3.12 and cached locked crates. Run `./run.sh` from this directory. Optionally supply the original lexical persistence directory as the first argument to regenerate the fixture from its checksummed receipts. The normal replay uses only this directory and the adjacent frozen persistence study. Five Rust tests, complete results, original comparison invariants, graph reopening and blind-prefix verification are included.

[API and graph contract](INTERFACE.md) · [Expanded results](expanded.json) · [Selected-observation example histories](traces.json) · [Fixed assertions](regression.py).
