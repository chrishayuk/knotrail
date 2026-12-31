# INVEST-009–016 · When does a second observation earn its price?

The selected policy earned 496 extra units by buying evidence on 888 of 6,048 opportunities. The same rule lost 416 units on a separate 864 opportunities with a reversed second sensor. A structural editing replay gave another warning. Saving 1,169 application calls by buying evidence cost 10,118 calls to obtain it.

Research only. The code lives outside both released libraries. No production grant, consumer adoption or statistical threshold follows from this study.

## Frozen design

See [PROTOCOL.md](PROTOCOL.md) for the design recorded before scoring. All streams are synthetic. The same two alternatives stay available. At each step, the worker sees the primary signs up to and including the current one and the current fee. A correct choice earns 4 units, an error loses 8, and abstaining earns zero. Paid checks cost 1 or 3 even if the worker then abstains. A continuous primary stream is supplied even after abstention. Applications without such a stream may get stuck after refusing to act.

The fixture supplier creates seven families, each with 32 fit, 16 selection and 48 held sequences of 18 opportunities. A further 48 held sequences reverse the sensor. Each persistent and temporary pair belongs to a single parent. All 288 ordinary evaluation parents are disjoint from fit and selection. Early histories can deliberately be identical across groups. These are generated replicates of supplied laws. They do not establish transfer to other tasks.

* Stable signs persist. Return switches after six rounds and switches back after another six. Drift changes the probability of the original sign linearly. For these conditions, primary and secondary signals independently match the target with probabilities 0.88 and 0.90. Reversal flips the secondary sensor on otherwise stable streams.
* Noise draws both signs and the target independently. Delayed draws fresh primary signs and uses the primary three steps back for the target after the first three rounds. Its secondary sign matches with probability 0.90.
* The paired challenge below controls which measurements can resolve a discrepancy. It intentionally includes dependent, indistinguishable measurements. The complete fixture code is in [study.py](study.py).

## 009–010 · A warning can have two futures

Six positive observations precede one negative observation. The next preferred alternative is negative in one continuation and positive in its sibling. Prior signs and price are identical. The chosen cell contains 266 teaching examples. Checking gained 476 gross units on them, so the worker buys at fee 1 and declines at fee 3. Without a check it abstains.

| Seventh decision | Checks | Correct | Errors | Net after fees |
|---|---:|---:|---:|---:|
| Additional measurement reveals the target | 48 | 48 | 0 | +144 |
| Additional measurement is identical across siblings | 48 | 24 | 24 | −144 |

The worker cannot tell these subsets apart before buying. Even afterwards a deterministic policy answering both members of an identical pair must miss at least one. Abstention on all 96 would tie the measured net of zero.

## 011–013 · Retention, return and refusal

On ordinary histories the worker made 1,126 switches, including 829 returns to an already used alternative. For this accounting control the incumbent starts positive. A first switch has the same cost in either policy. Subsequent reactivations after eviction cost two units each. Replaying the same decisions with eviction reduces net from 12,460 to 10,802. Retaining both breaks even at 1,658 / 4,294 ≈ 0.386 units per round charged from the first switch including that round. These are imposed prices. At two units per rebuild the no-check policy would outperform selective checking by 230 units. No graph was deleted.

[Post hoc recall audit](recall.json) on the original held decisions counts at least one correct choice in each of three phases. Immediate means following each latest observation.

| Policy | All phases | First decision on return | Final six decisions |
|---|---:|---:|---:|
| No checks | 47/48 | 4/48 | 123/288 |
| Selective | 48/48 | 15/48 | 173/288 |
| Immediate | 48/48 | 44/48 | 251/288 |

This measures behavioural reactivation of retained alternatives. It cannot establish explicit recognition of an environment. On pure noise the policy declined 248/864, bought 171 checks and lost 1,367 units. Always abstaining earns zero. The primary signal keeps arriving freely and the worker resumed 164 times immediately after a refusal on noise alone.

## 014–015 · Temporal search and controls

Rust enumerates 260 feature programmes using the current sign and combinations of a lag, window majority, change count, matching run or sum and an optional additional lag. Each cell contains counts of the four ordered second-sign and target pairs. The estimated best action must have strictly positive empirical value. Checking must strictly improve empirical value after fees. Unsupported cells abstain. There is no smoothing. Selection maximises total utility on separate groups with first-enumerated ties.

The winner uses the current sign, number of changes among the preceding three primary observations and the immediately preceding sign. Development score 4,327 versus 3,365 for current sign alone. The 4,032 fit and 2,016 selection rows require 1,572,480 programme-row assessments. Full training feedback costs 11,398 units at the declared check prices. This exceeds the observed 496-unit deployment gain. Rebuilding the fit for verification repeats that CPU work without purchasing further labels.

| Policy | Ordinary net | Reversed sensor net |
|---|---:|---:|
| Historical majority, ties abstain | 4,724 | 3,392 |
| Follow primary | 9,696 | 2,304 |
| Switch after two matching observations | 8,448 | 2,820 |
| Require two matching observations or abstain | 10,348 | 2,468 |
| Moving majority 3 / 5 / 8 | 9,064 / 9,220 / 7,040 | 3,108 / 3,284 / 3,388 |
| Learned cells, never check | 11,964 | 2,676 |
| Learned cells, always check | 4,484 | −460 |
| Learned cells, every low fee | 10,672 | 1,554 |
| Random, exact expected net at matched spend | 11,763.51 | 2,472.90 |
| Selective | **12,460** | 2,260 |

[Full results](result.json) include a sampled random assignment, additional fixed policies and group counts. Quotas match within sequence and price band. Integrating over uniform placements is exact for additive net because primary histories are invariant to purchases. Quotas are retrospective. No outcome determines placement.

Selective checking improved 165, tied 38 and damaged 85 ordinary parent totals against no checks. All 888 purchases cost one unit. Of these, 832 overrode a prospective abstention. The post hoc audit found 676 better outcomes, 174 worse and 38 unchanged. Reversed sensing gave 8 better and 52 worse. These are descriptive paired contrasts conditional on one fitted model. No threshold or policy was reselected.

## 016 · INVENT replay and transfer boundary

[bridge.py](bridge.py) freezes the above policy, then runs the archived INVENT-010 worker on 14 further synthetic sequences across arithmetic, relation composition and a one-turn score game. A separate arithmetic library learned two edits from 20 original source graphs. For each signal we construct a distinct graph under familiar or reversed wiring. A successful prior application supplies +1, a refusal supplies −1. The schedule of these conditions is imposed by the supplier. This tests a real graph intervention on a synthetic schedule.

A positive decision tries the prior. Refusal, negative choice or abstention leads to compact fresh search. The worker receives no target, duration, case identifier or future outcome during prediction. The scorer separately opens each result and checks 32 additional points per case, ordered wiring on every successful edit and unchanged sibling answers. All 252 final tasks completed with 8,064 correct target outputs and 8,064 protected outputs per policy. Selective deployment attempted 127 edits, 119 succeeded, 151 were possible. Ordering alone reproduced every always-try edit pin and search count.

| Deployment | Application calls | Additional measurement calls | Combined |
|---|---:|---:|---:|
| Compact fresh | 97,999 | 0 | 97,999 |
| Always try prior then compact | 111,027 | 0 | 111,027 |
| Historical majority | 97,015 | 0 | 97,015 |
| Learned cells, no purchases | 89,908 | 0 | **89,908** |
| Matched random placement | 89,463 | 9,916 | 99,379 |
| Selective | **88,739** | 10,118 | 98,857 |

These counts sum site and projection calls. The matched random diagnostic purchases the same number of observations per sequence and posted price, with different realised graph costs. If primary observations must be generated too, add 71,664 calls to history-dependent arms. Selective then costs 170,521. The common prior cost 3,800 teaching calls. [Bridge receipts](bridge.json) include the pins and other search counters. The table excludes teaching, policy fitting, database work, predicate checks, replay and elapsed time. It cannot establish lifetime savings. The 35 secondary checks would have to cost at most 1,169 calls in total to tie the same model using only the free observations.

Independent Zero, Maths and natural-language qualification remains open. No consumer data was used in this replay. The temporal search vocabulary was supplied. The graph editing study tests deployment of pre-existing transformations. It does not discover new temporal operators.

## Replay and experimental interface

Run `./run.sh` with Rust 1.88, cached locked packages and Python 3.12. Pass the absolute path of the sibling LEARN-INVENT-010 archive to include the optional bridge. The archive needs its original bin/dynamic executable and research/experiments/learn/invent010/worlds.py. The scripts use fresh temporary paths and compare deterministic reports byte for byte. Use `python3 -B smoke.py /path/to/learn-persistence` for just the contract checks.

The binary takes one database path and JSON lines. A fit needs a nonexistent path. Each sequence has 1–128 rows, each partition 1–1,024 sequences. IDs must be unique within a partition. The nonempty prefix before the first slash is the parent and must not cross partitions. The supplier is responsible for complete ancestry. Siblings share a partition and each row contributes one count. No independence correction is inferred.

```json
{"op":"fit","training":[{"id":"p/a","rows":[{"first":1,"second":-1,"target":-1,"price":1}]}],"check":[{"id":"q/b","rows":[{"first":1,"second":1,"target":1,"price":1}]}]}
{"op":"read","pin":"<fit pin>"}
{"op":"quote","pin":"<fit pin>","history":[1,-1],"price":1}
{"op":"answer","pin":"<fit pin>","history":[1,-1],"price":1}
```

Supply the primary sequence through the present observation. On purchase only, add an integer second sign to the answer request. A missing or null purchased measurement is a failure, zero is a tie, and both are charged and abstain. An unpurchased numerical reading is rejected. Fit signs and primary histories require ±1. Prices are integers from 0 to 1,000. The quote and answer calls are stateless. The caller must bind them to the same event and account for a purchase once. The worker records no live grants and enforces no spending limit.

The first Core revision stores the two grouped populations. Its child records all offers, development scores, the selected programme and cell counts. On cold load the worker verifies the expected pin, reconstructs both revisions from the evidence and checks their pins, then reads the model from the graph. Its cache is scoped to one immutable snapshot per process. No historical read authorises live deployment.
