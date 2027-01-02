# INVENT-BIND-001–016 · results

Run on 2 January 2027 on one arm64 Mac, against the [protocol](PROTOCOL.md) and the [contract](INTERFACE.md). Everything here is an internal, generated fixture. Nothing is published, promoted or released, and no claim is made about open language.

The run was repeated in a second folder. Models, fixtures, summary, the ambiguity report and the transfer report were equal byte for byte.

## What differs from the plan

- **The frozen binary was lost, and its pin changed twice.** `experiment.py` pins the hash of the `bind` binary. Models, fixtures and every report were equal between the second and third builds. Nothing can be compared with the first, and whether it was ever run against these fixtures is not recorded, so "no tuning after seeing results" rests on the commit history alone.

  | Build of `bind` | SHA-256 | Why it changed |
  |---|---|---|
  | Frozen on 31 December, from `63e5a2c0` | `e9266243264c0303468c4e63c652449e873709e575619e38894ded8c2ce82a7f` | The first pin. The file was in `/private/tmp` and a restart removed it |
  | Built again on 2 January, from `7e01b962` | `c7fa65ef696e99324282c92dae4f1675109ceead5d556dbd546a6aa098894abc` | Same source, built again, against Learn 0.1.0. The results above come from it |
  | After the merge, from `6797a9ba` | `f4c0cddf9011853942d07c5049d53f22e77dedb70cc614f73764449415b38243` | The merge brought Learn 0.2.0-alpha.1, which this build links. Pinned now |

- **The transfer probe needed a repair.** Its fit published a commit with a parent onto a branch that did not exist yet, which the engine refuses. The fork's branch is now started at the parent first, in a second write. The repair was made after the first failed fit and before any transfer result was seen.
- **Noise was not in the fixtures.** The protocol names it and no variant generated it. This is a deviation from the protocol. It was run afterwards on the same unguarded models, with a definition made after the first results were seen: [noise, added afterwards](#noise-added-afterwards).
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

## Seeds

Each result above rests on **one** seed stream for teaching, one for review and one for the held episodes, for words and for arithmetic. Repeating the run gives the same bytes, which shows it is deterministic and says nothing about other seeds. Since then [the unguarded binder was run on five more seed sets](GUARD-VERDICT.md#the-unguarded-binder-on-five-seed-sets), with the same counts in every condition but for one arithmetic episode, and with the cuts, the ambiguous pair and the second task as well.

## Noise, added afterwards

The protocol does not say what noise is. [Two readings](noise.py) were defined on 2 January 2027, after the results above were known, so both are post hoc. They ran on the unguarded binder, from the merged revision, twice with equal [results](results/noise.json).

**Tokens nobody taught, at random places of the held episodes.** The frozen models were audited and not fitted again.

| Held episodes | Exact episodes | Episodes with a wrong answer | Episodes abstained fully | Wrong answers | Non-zero answers recovered |
|---|---|---|---|---|---|
| Words, 1 token | 73 of 256 | 183 of 256 | 0 of 256 | **234** of 6,400 | 205 of 512 |
| Words, 3 tokens | 7 of 256 | 249 of 256 | 0 of 256 | **410** of 6,400 | 54 of 512 |
| Arithmetic, 1 token | 58 of 128 | 70 of 128 | 0 of 128 | **70** of 128 | 58 of 128 |
| Arithmetic, 3 tokens | 20 of 128 | 108 of 128 | 0 of 128 | **108** of 128 | 20 of 128 |

A word episode has 25 answers, two of them non-zero, so one episode can hold several wrong answers. An arithmetic episode has one.

This is the silent failure of the new-token condition again, now at places nobody chose. A token that lands between an anchor and its value is read as the value.

**One wrong answer in some teaching or review episodes.** New models were fitted and audited on the clean held episodes.

| Wrong answers put into | Words: rules that passed, of 8 | Words: exact episodes, of 256 | Arithmetic: rules that passed, of 2 | Arithmetic: exact episodes, of 128 | Wrong answers, of 6,400 and of 128 |
|---|---|---|---|---|---|
| Teaching, one episode | 7 | 192 | 1 | 64 | 0 and 0 |
| Teaching, one of each construction | 0 | 0 | 0 | 0 | 0 and 0 |
| Teaching, a quarter of the episodes | 0 | 0 | 0 | 0 | 0 and 0 |
| Review, one episode | 7 | 192 | 1 | 64 | 0 and 0 |
| Review, one of each construction | 0 | 0 | 0 | 0 | 0 and 0 |
| Review, a quarter of the episodes | 0 | 0 | 0 | 0 | 0 and 0 |

Every episode that is not exact here abstained fully.

A single wrong label removes the construction it is in, and that construction abstains. Nothing becomes wrong. **The binder has no tolerance for wrong labels at all**: it asks for exact answers on every episode, so one bad label in each construction leaves no rule. This is recorded as an open limit. The guard study does not address it.

## Is there room on the lexical consumer

Counted on 2 January 2027 on a development split only, with [a small program](headroom/src/main.rs) outside the consumer's checkout: its lexical model at `9057712e`, fitted on the first 9,000 stories of the 10,000-story training file, and the next 500 distinct stories of the same file. The 300 unseen stories were not read. A row is a word that follows one space, 88,500 in all, and the incumbent's answer is its most probable proposal. It is right on 24,622 rows, 27.8%.

**An upper bound, not room.** On 26,945 rows, 30.4%, the incumbent is wrong and the word is earlier in the same story. About two thirds of these are words such as `the` and `was`, in at least a tenth of the fit stories. It says only that the answer is somewhere in the story. Only 276 rows, 0.3%, have a word in fewer than two fit stories, which is what the binder calls a value.

**Rows where a frame picks out one earlier word.** A frame is what stands just before the row and stood earlier in the same story. It picks out a word when every earlier instance is followed by the same one. [All counts](results/frames.json).

| Frame before the row | Stood earlier in the story | Picks out one word | Pick right, incumbent wrong | Pick right, incumbent right | Pick wrong, incumbent right | Both wrong |
|---|---:|---:|---:|---:|---:|---:|
| The same two words, known from two fit stories | 9,651 | 7,239 · 8.2% | 985 · 1.1% | 1,337 | 637 | 4,280 |
| The same three words, known from two fit stories | 2,213 | 1,827 · 2.1% | 263 · 0.3% | 347 | 135 | 1,082 |
| Two frame words in order with the same number of other words between | 8,892 | 6,965 · 7.9% | 885 · 1.0% | 1,007 | 783 | 4,290 |
| The same, and the frame is in two fit stories | 8,862 | 6,936 · 7.8% | 879 · 1.0% | 999 | 778 | 4,280 |
| The same, and each frame word is in the story so far only there and here | 487 | 487 · 0.55% | 53 · 0.06% | 66 | 55 | 313 |

Shares are of all 88,500 rows. A frame word is one of the 188 words in at least a tenth of the fit stories, which is a supplied threshold. The last three rows have the shape the guard asks for, and the last is as strict as the guard: frame words exactly once.

- **A frame applies on about one row in twelve, and its pick is right on about three in ten of those.** Where the incumbent is wrong and the pick is right is 1% of rows at best.
- **A frame as strict as the guard requires is on one row in 180**, in 284 different shapes. Its pick gains 53 rows and loses 55. Stories repeat their frame words, so "exactly once" almost never holds.
- **The provisional bar cannot be met here.** It asks for 885 rows net with losses at most a quarter of gains. The two-word frame, with 985 gains and 637 losses, would have to keep every gain and shed more than five in six of its losses. The frame with values between, with 885 gains, would have to lose nothing. The strict frame has 53 gains in all.
- The simplest copy, the word that followed the last earlier use of the word before, gains 2,982 rows and loses 6,281. The consumer's own trials of a repeat model and of a word cache of the story gained 0.002 bits per byte or less, or were worse.
- **What this count leaves out:** a binding that reads a value through one frame and answers at a different one. Only a repeated frame is counted, because no rule has been taught on this text. It is one way to count, on one split.

**So the lexical consumer is closed as the first consumer for this binder: not through repeated frames.** Reading through one frame and answering at another was not counted, so this does not say never. The two-word frame nets 348 rows today against a bar of 885, and the strict frame has 53 gains in all. The guard study stands on its own, since it mends a real defect. No replacement consumer is chosen yet.

## For the engine

The transfer probe wanted a new branch and its first commit in one write. Today these are two, which the roadmap already lists as planned. This is one more concrete use of it.
