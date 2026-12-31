# BENCH-037–044 · When is it worth asking a different question?

**Learned correlations saved 55.5% of the answers on stable tasks. Indexed fresh search won on total CPU.** The same history that saved work against two scalar teachers added 11.6% CPU against a teacher that can batch the fixed questions. This is an argument for measuring the cost of obtaining evidence before choosing a discovery policy. The mechanism stays experimental.

This [protocol](VOCABULARY.md) tests an isolated synthetic learner. Neither the production library nor any application supplies an acquisition policy. The code runs in the non-publishable qualification package. There are no game, language or Maths inputs.

## How big is the search?

An item offers a set of attributes for each slot. A rule accepts an item if every slot includes its required attribute. A rejected item reveals neither the offending slot nor the missing attribute. Even the six-slot case admits 68,719,476,736 behaviours. At 15 slots there are 64^15 ≈ 1.24 × 10²⁷. For any pair of distinct rules, offering just one rule's required attributes distinguishes the two. All 1,000 rules per history are distinct, including on the stable distribution. They are new combinations of familiar predicates.

The large number alone is a poor measure of difficulty. A learner can leave other slots open and ask six balanced questions that identify one of 64 attributes. This is optimal in worst-case binary answers for exact identification over the full grammar. It also meets the mean lower bound for a uniform target. These statements concern the mathematical family, not the finite deterministic seeds. The depth and grouping are supplied. The researcher supplies the query strategy. There is no search over operators or proof of general computational invention.

## What experience buys

Each group has three slots. From previous solved tasks remember which second and third attributes went with each first attribute at that position. Identify the first with six questions. If a prior pair exists, ask one question that admits only the proposed triple at this position. Otherwise, or after rejection, ask twelve regular questions. A successful check saves eleven answers. An unsuccessful check costs one extra. With equal answer costs, the break-even probability of a correct proposal is 1/12 before accounting for lookup and update.

Each row below compares exactly 16,000 unseen whole programs on seeds 129–144. Independent qualification follows the complete history. It executes the singleton separating item and checks each slot by exclusion. Both verified methods acquired every target. Each fresh history required 63,000 answers.

| Relationships | Fresh answers | Verified answers | Saved | Verified range per seed | Wrong proposals rejected | Exact if trusted unchecked |
|---|---:|---:|---:|---:|---:|---:|
| Stable | 1,008,000 | 448,078 | 55.55% | 27,976–28,020 | 0 | 16,000 |
| Reassigned every 200 tasks | 1,008,000 | 641,815 | 36.33% | 39,973–40,260 | 16,142 | 3,200 |
| Independent attributes | 1,008,000 | 1,058,710 | −5.03% | 66,145–66,184 | 50,886 | 389 |

Development seeds 113–128 required 448,144, 642,494 and 1,058,706 verified answers respectively. Sparse and full execution agreed on the receipts for all 21 policies, both panels and all three populations. The separate batched control reproduced every fresh and joint receipt.

### BENCH-037 to 040 · depth and sparse knowledge

| Slots | Fresh | Verified, stable | Verified, reassigned | Verified, independent |
|---:|---:|---:|---:|---:|
| 6 | 144,000 | 62,028 | 86,113 | 151,444 |
| 9 | 216,000 | 93,339 | 132,341 | 227,040 |
| 12 | 288,000 | 127,136 | 182,674 | 302,599 |
| 15 | 360,000 | 165,575 | 240,687 | 377,627 |

The stable learner answered 5,098 cold fragment requests from scratch and verified the other 50,902. Storing the table while keeping fresh questions took 1,008,000 answers. Looking up a different key by a fixed cyclic permutation took 1,058,852. Checking the two predicted attributes independently took 498,980. The gain comes from using correlations to change which evidence is requested. No old executable program is invoked to produce a label.

### BENCH-041 · missing and withheld parents

With all direct proposals ineligible, ordinary fallback took 1,008,000 answers. Recording both first→second and second→third projections allowed 50,902 proposals to be composed and verified for 448,078 answers. This raised table storage from 1,920 to 3,200 bytes and writes from 56,000 to 168,000. The projections share training evidence with the direct proposal. Withholding access to one table leaves that information in the other two. A never-observed key still requires fresh search.

Closing every tenth stage raised the direct arm to 511,790 answers but coincided with depths 9 and 15. A follow-up closed 25 stages at each depth per history, in blocks of four. It took 505,256 answers. The alternate route restored 448,078 in both schedules. The [balanced regression](src/bin/vocabulary.rs) checks the exact totals.

### BENCH-042 and 043 · ambiguity and memory

Using only 0, 2, 4 or 6 answers about the first attribute before trying the last matching triple took **1,048,782 / 1,009,152 / 870,906 / 448,078** answers on stable tasks. Two answers just beat fresh on development and just lost on confirmation. Both the ambiguity and number of available keys vary here. The ceiling on retained slots is varied separately below with all six answers available.

| Slots | Table bytes | Stable answers | Replacements |
|---:|---:|---:|---:|
| 4 | 24 | 1,002,082 | 55,398 |
| 16 | 96 | 976,144 | 52,848 |
| 64 | 384 | 870,170 | 42,446 |
| 128 | 768 | 735,497 | 29,179 |
| 256 | 1,536 | 544,449 | 9,775 |
| 320 | 1,920 | 448,078 | 0 |

Bytes are table payload capacity on this build, excluding the container, harness and transient programs. No full target is indexed. Stable verified answers fell from 74,686 across the first 100 stages per history to 39,321 across the final 100, compared with 100,800 fresh in either block. After each change, costs rose again. The last two blocks on reassigned maps cost 78,308 and 51,132.

## BENCH-044 · the answer depends on the teacher

macOS arm64, Rust 1.88 release. Times below are median **process CPU milliseconds per 16,000 tasks**, normalised by repeated runs in a process. Percentage changes are medians of paired ratios and can differ from ratios of the displayed medians. Each pair uses the same tasks. Repeats measure timing variation, never new scientific samples.

| Teacher | Population | Fresh ms | Verified ms | Paired CPU change | Verified faster |
|---|---|---:|---:|---:|---:|
| Full item | Stable | 10.79 | 7.11 | −34.1% | 10/10 |
| Full item | Reassigned | 11.44 | 9.22 | −19.7% | 10/10 |
| Full item | Independent | 12.18 | 12.45 | +3.1% | 3/10 |
| Sparse | Stable | 6.16 | 5.57 | −15.9% | 10/10 |
| Sparse | Reassigned | 7.04 | 6.62 | −6.5% | 9/10 |
| Sparse | Independent | 7.30 | 7.70 | +6.3% | 1/10 |
| Indexed batch | Stable | 3.11 | 3.48 | +11.6% | 0/16 |
| Indexed batch | Reassigned | 3.10 | 3.69 | +20.7% | 0/16 |
| Indexed batch | Independent | 3.06 | 3.48 | +12.8% | 0/16 |

Scalar teachers used 10 rotating rounds of 12 repeats at local commit `27c1daa`. The dense teacher constructs a full item. Sparse evaluates the one restricted group. The stronger post-primary control used 16 alternating rounds of 24 repeats. Both policies built a 64-byte table of answers to the six fixed masks for every possible attribute once per history. Fresh can request all 18 answers per triple together. Verification has to wait for the first six, consult memory and sometimes request the other twelve. The batch teacher returns packed answers and is particularly favourable to this grammar. A separate test checks arbitrary masks against full execution.

Costs include generation, uniqueness checks, cold construction, discovery and updates, every miss, final qualification, process startup and teardown. On stable batched histories median acquisition-only elapsed time was 3.11 vs 12.44 ms **per 24 repeats**, excluding task generation and qualification. Median process peak RSS was about 2.61 vs 2.64 MB. The full JSON also records wall time and per-run work. These short local measurements do not predict production throughput.

For a linear additional CPU charge per elementary answer, the measured batch gap divided by the saved answers gives an estimated crossover of **0.64 ns on stable histories and 1.70 ns on reassigned histories**. This is a sensitivity calculation. A service charging per request or allowing concurrent answers has different economics. Independent attributes cost more answers and more CPU.

**Recommendation.** Keep the indexed fresh baseline. For each real consumer first test whether joint questions are legal, how much they cost, how many answers can be batched and whether a rejected proposal has an exact fallback. The next useful test would hide the grouping itself and charge for discovering which attributes predict one another. A general promotion policy has yet to qualify.

## Reproduce locally

From `experiments/learn` with the locked dependencies cached and Rust 1.88 installed, run the following.

```sh
./check-vocabulary.sh
python3 -B vocabulary.py timing > scalar.json
python3 -B vocabulary.py batch --rounds 16 --repeat 24 > batch.json
```

The first command checks five Rust tests and byte-compares [development](reports/vocabulary/dev.json) and [confirmation](reports/vocabulary/confirm.json) with the stored summaries, including digests of all per-history rows. Timings are opt-in. The same binary supports scalar and batched replay. No timing is a correctness gate.
