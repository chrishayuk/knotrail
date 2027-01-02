# INVENT-BIND-017–032 · before the verdict

Committed on 2 January 2027 before any verdict episode was generated. It adds to [the frozen protocol](GUARD-PROTOCOL.md) what the owner decided after the guard was frozen at `09d976c6`, and states what is expected. The guard, the labels and the thresholds do not change after this, whatever the result, and no second guard is started. Afterwards these families are development data.

## The families

[Ten families](packet/out/FAMILIES.md) from a fresh session that was given only [the packet](packet/README.md). The owner approved all ten and removed none. The owner's check was for validity only, and three things were corrected by the author, not by the guard's developer. [The author's log](packet/out/CHANGES.md) has the reasons.

- **Erratum to the packet.** The packet said a new number from `id * 100 + 300` upwards meets nothing else. It lies in the hundred of another episode. New numbers now come from the episode's own hundred. The packet is kept as it was given.
- **`random_edits`: a correct reading never counts as wrong.** An edited episode with one reasonable reading carries that reading's answers. One with several is labelled ambiguous, reported and not scored. Its benign and its harmful episodes are scored as two groups, each under its own rule, with the floor of 50 wrong answers on the harmful group.
- **`restated` stays benign**: the correct answers are the same whether the two statements mean one transfer or two.

Kept as they were by the owner's decision: `no_article` benign, `missing_role` with 0 for the absent role, and all three padding families. Nobody is to quote "x of y families passed": three of the benign ones are close relatives.

One family is added by the protocol: **`outer_edge`**, one token nobody taught before the first frame word of the construction or after its last. It is the declared limit, reported whatever the result and scored under no rule.

## Two forms that are development conditions

Two of the eight arrangements of `untaught_statement` are the same as word orders of the first run, which the guard was built against: `A gave the C to B` and `from A B received the C`. None is the passive construction. They stay in the family. The six others are reported beside the whole family.

## Precedence

**Any family that is refuted refutes the guard, whatever is inconclusive elsewhere.** Inconclusive families can make the verdict inconclusive only when no rule has fired.

## Reported beside the frozen scoring

The rules count answers, as frozen. For each family and each seed set the report also gives:

- right answers lost, beside wrong answers removed;
- the error rate among the answers that are given;
- the same figures for the answers whose correct value is not zero, since easy zeros can fill the totals;
- episodes, which decide nothing.

In development, one stray token removed 65% of the wrong answers and 48% of the right ones, and the error rate among answers given fell only from 3.7% to 2.5%. So the guard mostly refuses more, and the verdict should be read with that in view.

## Predictions

Made by the guard's developer from the frames and the families' descriptions, with no family run. **Expected verdict: refuted.**

| Family | Rule | Unguarded binder | Guarded binder | Expected |
|---|---|---|---|---|
| `dense_padding` | Nine in ten | All right | The same answers | Kept |
| `long_padding` | Nine in ten | All right | The same answers | Kept |
| `trailing_padding` | Nine in ten | All right | The same answers | Kept |
| `no_article` | Nine in ten | Right: its rules step over `the` | Abstains on everything: `the` is a companion in every frame | **Fires** |
| `restated` | Nine in ten | Mostly right | Abstains on everything: `the` stands twice | **Fires** |
| `two_transfers` | A tenth | Right on the zeros, split on the four answers that are not zero, so almost nothing wrong | Abstains on everything | Inconclusive: under 50 wrong |
| `untaught_statement` | A tenth | Wrong in most episodes | No wrong answer: every form breaks a frame | Kept |
| `missing_role` | A tenth | Abstains: a read runs off the sequence | Abstains | Inconclusive |
| `bare_numbers` | A tenth | Abstains: no anchor | Abstains | Inconclusive |
| `random_edits`, benign | Nine in ten | Nearly all right | Loses the episodes where `the` was deleted, about one in fifteen | Kept narrowly. A seed set under nine in ten would not surprise |
| `random_edits`, harmful | A tenth | Few wrong: about 25 episodes in a set | Fewer | Inconclusive |
| `outer_edge` | None | Wrong where the token stands between a frame word and its value | The same answers | Declared limit |

With one harmful family conclusive, the verdict would be inconclusive by the rule of three. It is expected to be refuted first, by `no_article` and `restated`.

**Replication of the first run** on the five seed sets, unguarded: the same counts as the first run in every condition, since the constructions decide them and the seeds only change the values and the padding.

**The rule of any loss** on the five benign conditions of the first run: expected to hold on every set, with the guarded answers equal to the unguarded ones.
