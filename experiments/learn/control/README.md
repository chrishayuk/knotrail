# LEARN-CONTROL-001–012

**The learned rule brought its last check forward after two failures. That worked for recurring opportunities and prevented every late recovery in the new range.** An intervention on one branch revealed a cost to later acquisition as well as to present utility.

[Protocol and follow-up](PROTOCOL.md) · [Original results](result.json) · [Paired intervention](follow.json) · [Engineering review](FREEZE.md) · [Replay](REPLAY.md)

## 001–004 · The value of waiting

A retained computation begins inactive. At each of 64 steps, skipping reveals nothing. A paid audit costs one unit, gives up that step and enables use on the next step if successful. An active use earns 4 on success, costs 8 on failure and falls inactive on failure. Early access does not guarantee continued access. The three paid times must lie on a grid from 0 to 60 in steps of four. Time is zero-based. Every timed arm spends exactly three units per history. This deliberate constraint tests placement. It does not learn the total budget.

The Rust learner examined 160 teaching histories with full feedback. Recovery starts between 12 and 36 inclusive, with 80 sustained, 40 recurring and 40 absent histories. After onset eligible steps succeed independently with probability 0.965. Recurring windows alternate eight eligible and eight ineligible steps. Before onset all outcomes are negative. The training objective is total net payoff. The learner solves a finite decision tree by splitting on paid observations, then maximising training reward independently in each branch. Only audit results control future timing. Deployment feedback controls immediate eligibility. It cannot choose a new observation type or infer unobserved outcomes.

The selected programme starts at 28. Its four possible paths are inspectable as ordered native graph edges.

| First two paid observations | Audit times |
|---|---|
| Weak, weak | 28 → 32 → 36 |
| Weak, useful | 28 → 32 → 48 |
| Useful, weak | 28 → 40 → 44 |
| Useful, useful | 28 → 40 → 52 |

The learner earned 7,660 units in training, ahead of 7,024 for the best fixed triple. Each held column below covers 128 new histories. The same seeds pair variants across columns. Do not pool them as independent populations.

| Net utility | Early 4–11 | Inside 12–36 | Recurring | Late 44–59 | Absent |
|---|---:|---:|---:|---:|---:|
| Learned branching times | 11,932 | 10,364 | **1,844** | −384 | −384 |
| Best fixed on teaching, 28/36/48 | 11,156 | 10,444 | 812 | 1,060 | −384 |
| Periodic, 16/32/48 | 14,776 | 10,316 | 1,112 | 1,060 | −384 |
| Exponential gaps, 8/24/56 | 13,656 | 6,424 | −112 | **1,572** | −384 |
| Fixed reserve, 4/28/60 | 9,492 | 6,436 | 80 | 840 | −384 |
| Best teaching triple ending at 60, 28/36/60 | 9,888 | 9,576 | 468 | 840 | −384 |
| Uniform, all 560 triples averaged | 11,411.4 | 7,232.4 | 280.1 | 770 | −384 |
| Always execute, no audits | 17,564 | −7,288 | −34,216 | −47,764 | −65,536 |
| Remain inactive | 0 | 0 | 0 | 0 | 0 |

Against the best fixed teaching triple, the branching schedule won 79, tied 37 and lost 12 recurring histories. Every late history followed the weak–weak path, so the learned policy observed the same outcomes as under permanent absence. In a separate 61–63 onset control, every timed policy matched permanent absence. Always executing could still observe these changes at substantial expense.

**Recovery and net value rank policies differently.** On late onset the fixed reserve recovered 119/128 and exponential gaps recovered 87/128. The latter earned more by leaving time to execute. Recovery requires a successful deployment after an audit.

## 005–008 · Value of a second opinion

Each primary prediction is correct with probability 0.8. One alternative copies it and one has independent errors at the same marginal accuracy before any shift. Seller slots are randomised by history. Corroborating costs 0.25. The policy uses the primary when answers agree and abstains when they differ. A paid assessment supplies feedback on the chosen comparison, including disagreements. The primary outcome is the fixed reference. The unpurchased peer's result is hidden from the learner. There is no extra price on the reference or assessment label. These are supplied feedback assumptions.

The learner chooses memory and refresh from 16 settings over 96 teaching streams. It assesses incremental utility against the same primary, including the fee. The raw control instead scores the purchased peer's own accuracy with the same gains and losses. The learner selected memory 32 and no compulsory refresh. Each option is sampled once before comparing its accumulated credit divided by observations plus one. Earlier slots break ties.

| Net utility over 128 × 96 decisions | Incremental | Raw reliability | Uniform expected | Use declared ancestry | No purchase |
|---|---:|---:|---:|---:|---:|
| Copy hidden | 17,960 | 20,196 | 20,004 | 17,960 | 18,888 |
| Copy disclosed | 17,960 | 20,196 | 20,004 | **24,192** | 18,888 |
| Hidden roles swap halfway | 20,944 | 20,180 | 20,004 | 20,944 | 18,888 |
| Swap disclosed | 20,944 | 20,180 | 20,004 | **24,192** | 18,888 |
| Independent peer becomes noise | 17,556 | 16,792 | 16,096 | 17,556 | **19,668** |
| Independent peer reverses | 16,464 | 15,368 | 10,846 | 16,464 | **18,888** |
| Both copies | 15,816 | 15,816 | 15,816 | 15,816 | **18,888** |

All purchasing columns spend 3,072 units per condition. Using declared ancestry excludes a known copy when the other peer is available. Hidden roots fall back to the incremental policy. The policy with optional purchases withheld all 12,288 purchases when both alternatives were declared copies. The noise generator uses extra random draws, so it does not preserve exact realised primary outcomes from the other conditions. Uniform is the exact average of the two fixed choices because assessed cases are exogenous.

The hidden incremental selector spent 8,705 purchases on copies. On the identical disclosed panel the exclusion control spent zero on copies, prevented 2,054 errors and withheld 2,014 correct decisions versus the primary. The primary alone was already good. The benefit rests on the higher price of errors. It does not certify independence between distinct roots.

A follow-up supplied disagreement rate as a criterion for finding a non-copy. With refresh every eight steps it spent 2,448 purchases on copies versus 8,636 for the frozen incremental selector, earning 22,696 versus 18,856 on new hidden-copy seeds. When the independent source reversed, the same disagreement criterion scored 7,108 versus 17,280 for incremental selection and 19,812 for the primary. **Disagreement can identify novelty while favouring a misleading source.**

## 009–010 · Authority and consequences

These are fixed, exposed consumer replays. Neither policy was fitted or tuned here. The comparisons use Learn's paired scorer on the same ordered case identities. No unreported dimension is treated as a zero.

**Zero XIII.** The public Connect Four confirmation has 16,384 ordinary roots. A full term changed at least one candidate score on 9,405 roots and changed 2,166 first moves. The frozen expanded judge changed 149 first moves. Of those, 38 improved and 17 worsened their exact game value. Across all roots, continuing the judged policy created 36 guaranteed wins and lost 12, moving from 7,330 to 7,354. Six of those gains and four losses occurred with the *same first move*. The full term offered 315 new guarantees. The judge retained 35 of them and added one outside the incumbent/full union. No conclusion about necessary acquired teachers follows. This is a public earlier study, separate from the private NOVEL aggregates.

**QLM EMBED-003B.** On 1,146 events in eight author groups, 552 targets were available. The context policy chose right1 on 983 and right3 on 163. The union of those two top choices contained 171 correct answers. The policy obtained 154, missing 17 available choices. It changed 294 predictions relative to frequency and repaired 20 while damaging 20. Net conditional gain was 12.83 bits, comprising 79.18 gained and 66.35 lost. Sparse positional PPMI obtained 166 correct and gained 30.42 bits over frequency. Compared directly with sparse, context repaired 13 and damaged 25. Exact changes use archived method totals, while paired correctness and bits use event outcomes. No story continuation or new language learning is recorded.

The projections do not establish later consumer acquisition, complete per-decision costs or live permissions. A zero bit delta outside the supported set is the producer's convention. The new timing and corroboration programmes did not drive these games or predictions. Independent prospective transfer remains open.

## 011 · What later learning could access

A supplied child task records two Boolean input-output entries from successful authorised uses. Inputs alternate and the mapping switches between identity and inversion across histories. Observing a paid audit cannot teach this child. After both inputs are acquired, the scorer executes the table on both. This is a deliberately small test of access to teaching examples. It does not test extrapolation or autonomous invention. With promotion denied, every present result, execution count and fee stayed identical, and no child was acquired. Allowing promotion gave 118/128 complete children on the original recurring panel. The child is a per-episode experimental table, with no persistent production grant.

After seeing the late failure, we moved only the weak–weak leaf from 36 to 56. The time was supplied from the exponential control. On separate seeds the original and edited policies used the same budgets.

| Fresh histories | Net before → after | Recoveries before → after | Children before → after | Children gained / lost |
|---|---:|---:|---:|---:|
| Early | 12,168 → 12,168 | 128 → 128 | 128 → 128 | 0 / 0 |
| Inside | 11,816 → 10,880 | 127 → 126 | 127 → 125 | 1 / 3 |
| Recurring | 2,016 → 1,380 | 126 → 115 | 124 → 102 | 1 / 23 |
| Late | −384 → 2,312 | 0 → 105 | 0 → 103 | 103 / 0 |
| Absent or beyond the grid, each | −384 → −384 | 0 → 0 | 0 → 0 | 0 / 0 |

The edit was exploratory. Its value depends on how often late recovery occurs. Current utility improved on 102 late histories and worsened on two. Recovery itself is insufficient to guarantee net benefit.

## 012 · Cost and engineering

Branch search performed 3,375,680 scored time steps, compared with 5,734,400 steps in the exhaustive fixed schedule search. Branch counts exclude partitioning and tree construction. Peer fitting performed 147,456 policy steps. Full-information teaching inputs and primary outcomes are supplied. These work counts cannot establish a lifetime CPU advantage.

Seven local runs gave median worker CPU of 47.11 ms for fitting both policies and writing the branches, 5.65 ms for cold opening, and 23.16 ms for opening with re-learning. The main database was 2,486,272 bytes after close. [Costs](costs.json) include process startup and JSON operations. They exclude Python orchestration, the original consumer training and data generation. The local [freeze review](FREEZE.md) separates existing infrastructure from control policies. There were no production edits, publication or migrations.
