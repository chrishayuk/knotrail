# The binding line · closed on 2 January 2027

**The binder does its own task exactly, on five seed sets, and no consumer we hold asks that kind of question.** The line stops here. It is not merged, and Learn 0.2 stays frozen.

## What was shown

All of it on generated fixtures, four constructions and a small arithmetic stream, on one machine. [The first run](RESULTS.md) rested on one seed stream. [The verdict run](GUARD-VERDICT.md#the-unguarded-binder-on-five-seed-sets) repeated it on five independent seed sets with the same counts, but for one arithmetic episode that agreed by chance.

- **Exact as taught:** 256 of 256 word episodes and 128 of 128 arithmetic episodes, also without padding, with longer padding, with decoys and with labels reversed and taught again.
- **Refusal under a cut:** with one read or the acquired subtraction cut, it abstains and gives no wrong answer, and answers as before when the cut is removed.
- **An ambiguity settled by one label:** 16 rules that teaching cannot separate split on the rows that could tell them apart, the probe picks the right row, and one label leaves 4 rules that are right on 64 of 64 new rows.
- **Reuse under a grant:** a second task on a fork is refused without the grant, gets 6,400 of 6,400 new answers with it, and leaves the parent unchanged.

## What was refuted

- **Agreement as a safety signal.** A new alias, another word order, a new token before each value and a withheld passive all gave unanimous wrong answers.
- **[The frame guard](GUARD-VERDICT.md).** It refused everything in two benign families on all five seed sets. It refuses more and does not tell good from bad.

## What was found and left

- **The outer edge.** One unfamiliar token outside the frame makes a third of the non-zero answers wrong. Teaching has no episode that could tell it from a decoy, so no guard mends it.
- **One wrong label** in teaching removes a construction.
- **Two transfers in one episode:** no wrong answer, and neither transfer read.

## What was supplied, not learned

- The grammar of a rule: one recurring word as anchor, and steps of one to three tokens from it.
- What counts as a value: a token that does not recur.
- The shape of the calculation, and the library with equality, subtraction and the gate, acquired in earlier studies.
- The curriculum, the labels and the schedule of promotion.
- The question: fixed for every episode, with the entities to ask about given apart from the text.

## Why it stopped

**No consumer we hold asks a fixed question about a statement.** [The count on three candidates](CONSUMERS.md) found that the binder's kind of rule reaches no case of bAbI and none of the reasoning gym. Those ask a question that names what to read. It reaches QLM's subtraction prompts, where there is nothing to bind. Lexical was closed earlier, [not through repeated frames](RESULTS.md).

[Disagreement in place of a guard](DISAGREEMENT.md) is shelved, not tested and not refuted. It would make safer a binder that nothing can use yet.

## The one condition for reopening

A binder that **takes its anchor from the question and chooses which mention to read.** It must:

- match a hand-written rule of the last mention on bAbI task 1;
- beat that rule on tasks 2 and 3, which need several facts;
- do both on the bAbI file that QLM pins, and on cases that were not used to choose the rule.

The count here is weak evidence for it: 41 of 50 on task 1, with the step chosen on the same cases, and nothing on tasks 2 and 3. **It is not started.**

## For QLM, apart from binding

QLM Foundation gets none of its 1,000 arithmetic prompts. That is a gap in QLM and not a binding problem: each prompt is one fixed construction. The incumbent to match is a plain calculator, which a learner can equal and not beat. It may suit the earlier work on acquired computations. It is noted here for QLM's own list and nothing was filed.

## What stays as it is

- **Learn 0.2** stays frozen at 0.2.0-alpha.1. Its condition, a positive result on a consumer, was not met.
- **The branch `learn/invent-bind`** stays unmerged, as research.
- **The ten verdict families** are development data.
- **`paired.py`** is pinned to Learn 0.1.0 on Knotrail 0.10.2 and now says so.
