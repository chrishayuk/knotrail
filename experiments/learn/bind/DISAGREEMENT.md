# Disagreement in place of a guard · one page

**Shelved on 2 January 2027: not tested, not refuted.** It would make safer a binder that no consumer we hold can use, so it waits for [the reopening condition](CLOSING.md#the-one-condition-for-reopening).

A sketch for the owner. It is not a protocol and nothing is built.

**The idea.** [The guard was refuted](GUARD-VERDICT.md) because it required every word that stood in every taught episode. Teaching cannot say which of those words matter. That is an ambiguity, and the binder already has a way with ambiguity: rules that teaching cannot separate all survive, they abstain where they disagree, and [one chosen label](RESULTS.md) settles it. So a rule's conditions are treated as the undecided thing.

## How it would work

- **Each rule carries conditions, each in one of three states:** needed, not needed, unknown. The conditions are those of the guard: each companion word is present, it stands in the taught order, and each closed gap has the taught number of values. One more is added for the step itself: every token stepped over was seen in that place in teaching.
- **After teaching every condition is unknown.** Teaching satisfied all of them, so the rule that needs a condition and the rule that does not both fit.
- **An episode that breaks an unknown condition is a disagreement.** One version of the rule answers and the other says there is nothing to read. The binder abstains, with the condition as the reason.
- **The probe asks for a label.** From a pool of unlabelled episodes it takes the one that settles most, as it does today. The label is the episode's answers, or that there is nothing to read.
- **A label settles the conditions that episode broke.** If the rule's answer is right, they are not needed. If it is wrong, they are needed.

## What has to be supplied

- The kinds of condition. They are the guard's, so nothing new in kind, but the list is an assumption and is declared.
- That "nothing to read" counts as a vote. Today only two different answers make a split.
- Whether a label settles a condition for one rule or for every rule that has the same word. For every rule is cheaper in labels and is a further assumption. It would be measured both ways.
- A label that may say "nothing to read".

## Why the set stays finite

Conditions are joined by "and", so a rule with n conditions does not need its 2ⁿ versions kept. One state for each condition is enough. The largest frame in the study has five members and four gaps, so a rule carries about a dozen states, and eight rules under a hundred.

The cost is in one place. An episode that breaks two unknown conditions at once, with a wrong answer, says that one of them is needed and not which. Both stay unknown until an episode breaks one alone.

## How it would be measured

The question is how many labels it takes to be safe and useful, so the result is a curve, not a verdict at one point.

- **The axis:** labels asked for, from none upwards.
- **At each point, on held episodes, family by family:** wrong answers, right answers given, and abstentions, with the non-zero answers apart.
- **Two ends to compare with.** With no labels it is the refuted guard. The unguarded binder is the other end: all the coverage and all the wrong answers.
- **One figure to report:** the labels needed to keep nine in ten of the unguarded right answers in each benign family with no wrong answer in a harmful one. The guess is one label for each construction and each kind of change, four to eight for `no_article` and `restated`.
- **Controls:** labels chosen at random instead of by the probe, and one wrong label, since [a single wrong label still removes a construction](RESULTS.md).
- **New verdict families,** written after the freeze by a session that has not seen it. The ten of the last verdict are development data now.

## What it would not mend

- **The outer edge.** No condition concerns a token outside the frame. That is [a limit of the teaching data](GUARD-VERDICT.md#the-outer-edge-and-the-decoys).
- **One label generalises from one episode.** "Not needed" is learnt from a single case, and a later episode can break the same condition harmfully. This is where wrong answers could come back, and the curve would show it.
- **Rules without companions,** as in arithmetic, have only the condition on the step.
- **What [the count of consumers](CONSUMERS.md) found.** None of the three candidates needs this. Their rules fail earlier, for want of an anchor taken from the question.
