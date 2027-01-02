# The rest of the first run on five seed sets · predictions

Committed on 2 January 2027 before [the program](replicate.py) was run. The verdict run replicated the held conditions of [the first run](RESULTS.md) on five seed sets. Three parts of the first run still rest on one seed stream: the cuts, the ambiguous pair and the transfer to a second task. They are run here on the same five sets, unguarded.

What differs from the first run, by need:

- **The ambiguous pair had no seed.** Its episodes were written out by hand. Here each set draws its own anchor, its own values, the sizes of the three contrasts and the order of the pool. The shape is the same: a value on each side of one anchor, doubled, so that teaching cannot say which of the two is read.
- **The second task** takes its teaching, review and new rows from new streams, 39301 onwards, and its parent from the words model of each set.

## Predicted, on each of the five sets

| Part | Predicted |
|---|---|
| Cut of one read, words | 192 episodes exact, 64 abstain fully, no wrong answer |
| Cut of one read, arithmetic | 64 exact, 64 abstain, no wrong answer |
| Cut of the acquired subtraction | Every episode abstains, words and arithmetic |
| Cuts removed | Every answer as before |
| Ambiguous teaching | 16 rules fit and all pass |
| The pool | Agreement on the row without contrast, a split on the three others, 0, 64, 64 and 96 pairs in disagreement |
| The probe | Picks the row with both contrasts |
| One label, in either world | 4 rules left, 64 of 64 new rows right |
| Refusals | Overlapping origins, a limit of one trial, a label on an audit, an unknown cut and a stale pin are refused, and a refused fit leaves no file |
| Second task: fit | Refused without the grant and with overlapping origins. 36 pairs tried, 2 kept |
| Second task: new rows | 6,400 right, none wrong, none missing |
| Second task: new token before each value | 1,536 right, 64 wrong, 4,800 missing |
| Second task: grant cut, subtraction cut | 6,400 missing each |
| Second task: one parent read cut | 4,800 right, 1,600 missing |
| Second task: cuts removed, parent | As before, and the parent reads the same |

The counts follow from the constructions, so the same figures are expected on every set. A difference on any set is reported as one.
