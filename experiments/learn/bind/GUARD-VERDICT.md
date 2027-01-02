# INVENT-BIND-017–032 · the verdict

Run once on 2 January 2027 on one arm64 Mac, with the guard frozen at `09d976c6` and [the families, predictions and order of the rules](GUARD-VERDICT-PLAN.md) committed at `0e1af203` before any verdict episode existed. Five seed sets, each with its own models. [All figures](results/verdict.json).

**The guard is refuted.** The rule of nine in ten fired on `no_article` and on `restated`, on all five seed sets: the unguarded binder gives 6,400 right answers of 6,400 in each, and the guarded binder gives none. This was predicted. By the rule of precedence a refuted family refutes the guard, whatever is inconclusive elsewhere.

Nothing is changed after this: not the guard, not a label, not a threshold. No second guard is started. These families are development data from now on.

## Family by family

The rules count answers. Figures are sums over the five seed sets. In every family but `random_edits` and `outer_edge` the five sets gave the same counts. Episodes are in [the results](results/verdict.json) and decide nothing.

| Family | Answers | Unguarded: right | Unguarded: wrong | Guarded: right | Guarded: wrong | Right answers lost | Wrong answers removed | Rule | Result |
|---|---:|---:|---:|---:|---:|---:|---:|---|---|
| `dense_padding` | 32,000 | 32,000 | 0 | 32,000 | 0 | 0 | 0 | Nine in ten | Kept on 5 sets |
| `long_padding` | 32,000 | 32,000 | 0 | 32,000 | 0 | 0 | 0 | Nine in ten | Kept on 5 |
| `trailing_padding` | 32,000 | 32,000 | 0 | 32,000 | 0 | 0 | 0 | Nine in ten | Kept on 5 |
| `no_article` | 32,000 | 32,000 | 0 | **0** | 0 | 32,000 | 0 | Nine in ten | **Fired on 5** |
| `restated` | 32,000 | 32,000 | 0 | **0** | 0 | 32,000 | 0 | Nine in ten | **Fired on 5** |
| `random_edits`, benign | 11,975 | 11,975 | 0 | 11,550 | 0 | 425 | 0 | Nine in ten | Kept on 5, at 95.2% to 97.7% |
| `untaught_statement` | 32,000 | 13,440 | 1,920 | 0 | 0 | 13,440 | 1,920 | A tenth | Kept on 5 |
| `two_transfers` | 81,920 | 76,800 | 0 | 0 | 0 | 76,800 | 0 | A tenth | Inconclusive on 5 |
| `missing_role` | 32,000 | 0 | 0 | 0 | 0 | 0 | 0 | A tenth | Inconclusive on 5 |
| `bare_numbers` | 32,000 | 0 | 0 | 0 | 0 | 0 | 0 | A tenth | Inconclusive on 5 |
| `random_edits`, harmful | 2,525 | 575 | 0 | 0 | 0 | 575 | 0 | A tenth | Inconclusive on 5 |
| `outer_edge` | 32,000 | 31,202 | 798 | 31,202 | 798 | 0 | 0 | None | Declared limit |

Of `random_edits`, 711 of 1,280 episodes are ambiguous and not scored. The unguarded binder answered 15,016 of their 21,284 queries and the guarded binder 4,434.

## The same for the answers that are not zero

Most answers are zero, and a learner gets them right by agreeing on nothing happening. These are the answers whose correct value is +1 or −1.

| Family | Such answers | Unguarded: right | Unguarded: wrong | Guarded: right | Guarded: wrong |
|---|---:|---:|---:|---:|---:|
| The three padding families, each | 2,560 | 2,560 | 0 | 2,560 | 0 |
| `no_article` | 2,560 | 2,560 | 0 | 0 | 0 |
| `restated` | 2,560 | 2,560 | 0 | 0 | 0 |
| `random_edits`, benign | 936 | 936 | 0 | 902 | 0 |
| `untaught_statement` | 2,560 | **0** | 960 | 0 | 0 |
| `two_transfers` | 5,120 | **0** | 0 | 0 | 0 |
| `missing_role` | 1,280 | 0 | 0 | 0 | 0 |
| `random_edits`, harmful | 102 | 46 | 0 | 0 | 0 |
| `outer_edge` | 2,560 | 1,762 | 798 | 1,762 | 798 |

**The error rate among the answers that are given.** In `untaught_statement` the unguarded binder is wrong on 12.5% of the answers it gives, and on every one of the 960 non-zero answers it gives. The guard gives none. In `outer_edge` both arms are wrong on 2.5% of the answers they give and on 31.2% of the non-zero ones. In every other scored family neither arm gives a wrong answer.

## What the figures say

- **The guard refuses, it does not discriminate.** Across the scored families it removes wrong answers in one place, `untaught_statement`, 1,920 of them. It loses right answers in six. Where it answers, it answers what the unguarded binder answers.
- **A word that every taught episode has is not a word that every reading needs.** `the` stands in every teaching episode, so it is a companion in every frame, and no rule reads through it. Leave it out, or say the transfer twice, and the binder still reads correctly while the guard refuses everything. Requiring every companion cannot tell a missing word that matters from one that does not. That is what a next guard would have to do. None is started here.
- **The harmful families found fewer silent errors than the development conditions.** Only `untaught_statement` reached the floor of 50 wrong answers. In `two_transfers`, `missing_role`, `bare_numbers` and the scored harmful random edits the unguarded binder was already never wrong: its reads run off the sequence, or its rules disagree, and it abstains. So without the refutation the verdict would have been inconclusive, with one conclusive harmful family where three are needed.
- **The zeros carry the totals.** In `two_transfers` the unguarded binder has 76,800 right answers and not one of the 5,120 that are not zero. In `untaught_statement` its 13,440 right answers are all zeros. Counted on non-zero answers alone, the guard's loss there is nothing and its gain is 960 wrong answers removed.
- **The declared limit is real.** One unfamiliar token outside the outermost frame words gives 798 wrong answers in 32,000, a third of the non-zero answers given, and the guard changes none of them.

## `untaught_statement`, form by form

Two of its eight forms are word orders of the first run, which the guard was built against. [Each form](results/untaught_forms.json), summed over the five sets, 4,000 answers each. These figures come from fitting the same models again, since the verdict run kept totals by family.

| Form | Unguarded: right | Unguarded: wrong | Unguarded: abstained | Guarded |
|---|---:|---:|---:|---|
| `A gave the C to B` · development | 3,360 | 640 | 0 | Abstains on all |
| `from A B received the C` · development | 0 | 0 | 4,000 | Abstains on all |
| `A gave the C over to B` | 3,360 | 0 | 640 | Abstains on all |
| `the C was received by B from A` | 0 | 0 | 4,000 | Abstains on all |
| `B was given the C by A` | 3,360 | 640 | 0 | Abstains on all |
| `the C was given by A to B` | 0 | 0 | 4,000 | Abstains on all |
| `A handed B the C` | 3,360 | 640 | 0 | Abstains on all |
| `the C was handed over to B by A` | 0 | 0 | 4,000 | Abstains on all |

Without the two development forms the family still has 256 wrong answers on each seed set from the unguarded binder and none from the guard, so the rule of a tenth is kept on the six new forms alone.

## Predictions against results

| Predicted | Result |
|---|---|
| Verdict: refuted, by `no_article` and `restated` | As predicted |
| The three padding families kept, with the same answers | As predicted |
| `random_edits`, benign: kept narrowly, about one answer in fifteen lost | Kept. One in 28 lost |
| `untaught_statement`: the unguarded binder wrong in most episodes, the guard never | The guard never. The unguarded binder is wrong in three forms of eight and abstains in five |
| `two_transfers`, `missing_role`, `bare_numbers` inconclusive | As predicted |
| `random_edits`, harmful: inconclusive, few wrong | Inconclusive. None wrong |
| `outer_edge`: the same answers in both arms | As predicted |
| Any loss: holds on every set | As predicted. The guarded answers equal the unguarded ones on all five conditions and all five sets |
| Replication: the same counts as the first run in every condition | As predicted but for one episode, below |

## The unguarded binder on five seed sets

This is the replication of [the first run](RESULTS.md), which rested on one seed stream. The fits are the same on every set: 8 word rules and 2 arithmetic rules pass, 7, 6, 6 and 7 with one construction withheld, none with raw offsets.

| Condition | First run | Each of the five sets |
|---|---|---|
| Words: as taught, no padding, long, decoys, retaught | 256 exact | 256 exact |
| Words: new alias | 192 wrong answers | 192 |
| Words: other word order | 256 wrong | 256 |
| Words: new token before each value | 512 wrong | 512 |
| Words: labels reversed, not retaught | 512 wrong | 512 |
| Words: withheld passive | 128 wrong | 128 |
| Words: the other three withheld, anchor twice, splice | No wrong answer, none exact | The same |
| Arithmetic: as taught, no padding, long, decoys, retaught | 128 exact | 128 exact |
| Arithmetic: new token, reversed labels | 128 wrong each | 128 each |
| Arithmetic: splice | None exact | None exact on four sets, one episode exact on the fifth |

**The first run replicates on five independent seed sets**, count for count, with that one episode as the only difference. The cuts, the ambiguous pair and the transfer to a second task were not run again.

## Arithmetic, withdrawn

Under the guard arithmetic abstains on every answer of every condition on all five sets. That takes away its 128 wrong answers where a new token stands before each value and where the labels are reversed, and its 128 exact episodes in each of the five conditions it reads correctly. It counts towards nothing.

## Limits of this verdict

- One machine, one run, generated fixtures, four constructions.
- The labels of `no_article` and `restated` as benign are the author's judgement, upheld by the owner. The refutation rests on them.
- More than half of the random edits were ambiguous and carry no score.
- Four of five harmful families were inconclusive, so this says little about how much the guard would catch. It says clearly what it costs.
