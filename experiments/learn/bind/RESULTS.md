# INVENT-BIND-001–016 · results

Run on 2 January 2027 on one arm64 Mac, against the [protocol](PROTOCOL.md) and the [contract](INTERFACE.md). Everything here is an internal, generated fixture. Nothing is published, promoted or released, and no claim is made about open language.

The run was repeated in a second folder. Models, fixtures, summary, the ambiguity report and the transfer report were equal byte for byte.

## What differs from the plan

- **The frozen binary was lost.** `experiment.py` pinned the hash of a build in `/private/tmp` that a restart removed. The binary was built again from this branch and the pin was changed to the new build (`c7fa65ef…`). After the branch with the abstraction study was merged in, the experiments here build against Learn 0.2.0-alpha.1, so the pin changed once more (`f4c0cddf…`). Models, fixtures and every report replayed equal from the merged revision. Whether the first build was ever run against these fixtures is not recorded, so "no tuning after seeing results" rests on the commit history alone.
- **The transfer probe needed a repair.** Its fit published a commit with a parent onto a branch that did not exist yet, which the engine refuses. The fork's branch is now started at the parent first, in a second write. The repair was made after the first failed fit and before any transfer result was seen.
- **Noise is not in the fixtures.** The protocol names it. No variant generates it, so it was not tested.
- The transfer probe is an added stage, written after the first stage was inspected, as its own header says.

## Fitting

| Model | Rules that fit | Passed review | Trials | Visits |
|---|---|---|---|---|
| words | 8 | 8 | 201,600 | 8,346,274 |
| words, reversed labels | 8 | 8 | 201,600 | 8,346,265 |
| words, raw offsets only | 0 | 0 | 26,208 | 2,103,986 |
| words without frame 0, 1, 2, 3 | 7, 6, 6, 7 | all | 158,400 to 187,200 | 4.0 to 8.1 million |
| arithmetic | 2 | 2 | 864 | 564 |
| arithmetic, reversed | 2 | 2 | 864 | 564 |
| arithmetic, raw offsets only | 0 | 0 | 216 | 183 |

Every search stayed far below its limits of 2 million trials and 100 million visits. Raw offsets fit nothing: skipping recurring tokens is what makes a rule possible here.

## Held episodes

Words has 256 episodes of 25 queries each, 512 of them with a non-zero answer. Arithmetic has 128 episodes of one query.

| Condition | Words: exact episodes | Words: wrong answers | Arithmetic: exact | Arithmetic: wrong |
|---|---|---|---|---|
| As taught | 256 | 0 | 128 | 0 |
| No padding | 256 | 0 | 128 | 0 |
| Long insertions | 256 | 0 | 128 | 0 |
| Decoy participants | 256 | 0 | 128 | 0 |
| Anchor said twice | 0, all abstain | 0 | 0, all abstain | 0 |
| Spliced prefix | 0, all abstain at least once | 0 | 0, all abstain | 0 |
| Verb replaced by a new alias | 0 | **192** | 0, all abstain | 0 |
| Other word order | 0 | **256** | not run | |
| New token before each value | 0 | **512** | 0 | **128** |
| Labels reversed, not retaught | 0 | 512 | 0 | 128 |
| Labels reversed, retaught | 256 | 0 | 128 | 0 |
| Fixed addresses | 4 | | 6 | |
| Supplied frame-aware reader | 256 | | 128 | |

**The learner matches the supplied reader on what it was taught, and on padding, length and decoys.** It abstains correctly on a repeated anchor and on a splice.

**It fails without saying so in three conditions.** A new alias, another word order and a new token beside each value all give unanimous wrong answers. With a new token, every non-zero answer is wrong and almost nothing abstains. The rules step a fixed number of non-recurring tokens from an anchor, so an unfamiliar token in the way is read as the value. Agreement among the rules is no protection, since they share that assumption.

## A construction withheld from teaching

| Withheld | Result on its 64 episodes |
|---|---|
| A gave B the C | All abstain |
| B received the C from A | All abstain |
| the C was given to B by A | **All wrong**, 128 wrong answers, unanimous |
| A handed the C over to B | All abstain |

Three of four unseen constructions are refused. The passive is answered with rules learned from the others, wrongly and with full agreement.

## Cuts

Cutting one read leaves 192 of 256 word episodes exact and the rest abstaining, and 64 of 128 in arithmetic. Cutting the acquired subtraction makes every episode abstain. With the cut removed, every answer equals the first run. No cut produced a wrong answer.

## An ambiguous pair

Sixteen rules fit teaching that cannot tell two calculations apart. On four new rows they agreed on the uninformative one and split on the other three. The probe picked the row that separates most pairs, 96. After one label for that row, in either of the two possible worlds, four rules were left and 64 of 64 new rows were right. Overlapping origins, a trial limit of 1, a label on an audit, an unknown cut and a stale pin were each refused, and a refused fit left no file.

## Transfer to a second task

On a disposable fork of the words model, a new task was fitted on 16 teaching and 8 review episodes from new origins: is the second queried entity the one that now holds the first. It searched 36 pairs of comparisons over the parent's reads and kept 2.

| Condition | Correct | Wrong | Abstained |
|---|---|---|---|
| New episodes | 6,400 | 0 | 0 |
| New token before each value | 1,536 | **64** | 4,800 |
| Grant cut | 0 | 0 | 6,400 |
| Parent's subtraction cut | 0 | 0 | 6,400 |
| One parent read cut | 4,800 | 0 | 1,600 |
| Cuts removed | 6,400 | 0 | 0 |

Without the laboratory grant the fit is refused, and so is teaching that overlaps the parent's origins. The parent model read the same before and after.

The child inherits the parent's weakness: the new-token condition still yields wrong answers, though far fewer, since most rows now abstain.

## Cost

One process at a time, wall clock, one run: all ten fits 1.3 s, the largest 0.38 s. All audits 2.7 s. The whole first stage took 4.3 s, the ambiguity stage 0.3 s and the transfer stage 1.3 s. Model files are 0.16 to 2.1 MB.

## What this supports

- Role bindings can be found from signed consequences alone, within a supplied grammar of anchors and steps and a supplied shape of calculation.
- Abstention works for missing, repeated and conflicting anchors.
- **Abstention does not cover unfamiliar tokens between an anchor and its value, or an unseen construction that familiar anchors happen to cover.** A next study should test a guard for these before anything rests on unanimity.
- A second task can reuse the bindings under an explicit grant, and cutting what it depends on withdraws it.

## For the engine

The transfer probe wanted a new branch and its first commit in one write. Today these are two, which the roadmap already lists as planned. This is one more concrete use of it.
