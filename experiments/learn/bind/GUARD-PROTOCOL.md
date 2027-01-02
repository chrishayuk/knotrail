# INVENT-BIND-017–032 · a guard against silent wrong answers

**Draft of 2 January 2027, for the owner's review. Not frozen, and nothing in it has been run.** The predictions below come from reading the rules of the first models and the fixture generator. No guard code exists.

Scope is as in the [first protocol](PROTOCOL.md): an isolated research executable, generated fixtures, no publication, no release, no consumer changes, and the 0.2 candidate stays frozen.

## The question

[The first run](RESULTS.md) found rules that agree with each other and are wrong: after a new token beside a value, a new alias, another word order, and a construction withheld from teaching. Can the binder learn, from the same teaching, when a rule's reading of an episode is unsupported, and abstain there, without abstaining where it is right today?

## The guard under test

One rule, stated before any code. **A rule answers only inside the frame it was taught in.**

- A token is *recurring* if it is in at least two teaching episodes, as today. Every other token is a *value*. No token classes are supplied, and a value nobody has seen is an ordinary value.
- The *companions* of a rule are the recurring tokens that are in **every** teaching episode that contains the rule's anchor. They are found from teaching. Padding is in some episodes and not in others, so it is never a companion.
- The rule's *frame* is the anchor and its companions in their taught order, with the number of values between each neighbouring pair. Recurring tokens that are not companions are ignored, so padding and length do not change a frame.
- At audit a rule abstains unless each companion is there exactly once, in the taught order, with the taught number of values in every gap between two members of the frame.
- **Position is relative to the anchor and its companions. It is never an absolute index.**
- Gaps before the first member and after the last are *open* and are not counted, because decoys sit there and the rule reads the nearest value correctly.

Supplied, and to be declared in the results: the threshold of two episodes for recurring, "every" for a companion, "exactly once", and the exemption of open gaps. Learned: the anchors, the companions, their order and the gap counts.

## What it cannot do

An extra token in an open gap looks the same as a decoy. In `the x C` the value is the second token after `the`, and in `the C x` it is the first. Order and recurrence do not tell these apart, so a guard of this kind either abstains on decoys or stays wrong there. This one stays wrong. A rule with no companion has no closed gap at all.

This is declared now so that it cannot be found later and explained away.

## Predictions, before any run

| Condition | Unguarded today | Predicted with the guard | Why |
|---|---|---|---|
| As taught, no padding, long insertions, decoys | All exact | All exact, no new abstention | Frames are unchanged, and decoys are in open gaps |
| Unseen values | Exact | Exact | A value is any non-recurring token |
| New alias for the verb | 192 wrong | 0 wrong, all abstain | The anchor or a companion is missing |
| Other word order, all tokens familiar | 256 wrong | 0 wrong, all abstain | Order or a gap count differs in each of the four |
| Withheld passive, all tokens familiar in other frames | 128 wrong | 0 wrong, all abstain | The rule on `to` was taught with `handed`, `the` and `over`, which are missing |
| New token before each value, words | 512 wrong | 0 wrong, all abstain | Every construction has a value in a closed gap |
| New token before each value, arithmetic | 128 wrong | **128 wrong, unchanged** | One anchor, no companion, no closed gap |
| One stray token at a random place | 234 and 70 wrong | Fewer, **not zero** | Caught in closed gaps only |
| Labels reversed and not retaught | All wrong | All wrong | The frame is the same. Only teaching can show this |
| Anchor said twice, spliced prefix | Abstain | Abstain | As today |

If two or more rows turn out wrong in direction, the reasoning behind the guard is not understood. Stop, write that down, and do not adjust the guard to fit.

## Order of work

1. **Freeze this protocol** by commit, after the owner's review.
2. **Development.** The four known failures, the noise conditions and every condition of the first run are development cases. The guard may be changed while looking at them, and every change is recorded.
3. **Freeze the guard**: source, binary hash and the models of all seeds, before step 4 exists.
4. **Generate the verdict families.** They are written after step 3 by someone who has not read the guard's code: the owner, or a fresh agent given only the fixture format and this section. The owner approves the list before it is generated.
5. **One verdict run.** No change to the guard afterwards. Anything learned from it starts a new study.

## The verdict families

The four known failures do not count towards the verdict. The families must:

- be new kinds of change, at least six, and none a copy of a development condition;
- include **benign** changes, where the taught reading stays right and the guard should answer, and **harmful** ones, where it is wrong and the guard should abstain, in roughly equal number, each labelled by the generator and not by the guard;
- include at least one family of random edits (insert, delete, move, substitute, at seeded places) so that nobody chooses where the change falls;
- include changes built only from familiar tokens in familiar neighbourhoods;
- include changes in open gaps, which this guard is expected to miss.

Truth comes from the generator, which knows the roles. Where an edit removes a role's value, the only right response is to abstain.

## Seeds and sizes

Five independent sets of seeds for teaching, review and held episodes: 39001–39015 for words and 39101–39115 for arithmetic, three per set. Sizes as before: 16 teaching, 8 review and 64 held episodes for each construction. Each set fits its own models. Results are given for each set, with the smallest and largest, and never only as a mean.

## What is reported

For every condition and family, on every seed set, side by side for three arms: **always abstain**, **the unguarded binder** and **the guarded binder**.

- **Wrong answers**, as instances and as episodes with at least one.
- **Abstentions**, split into right to abstain and needless.
- **Coverage**: right answers over answerable instances, for all answers and for the non-zero ones alone, since most answers here are zero.
- The supplied frame-aware reader on the benign conditions, as the ceiling.
- Cost of finding frames and of each audit, and the size of what is stored.

## What kills the idea

- **Loss where it works.** Any wrong answer, or any new abstention, on the taught, unpadded, long, decoy or unseen-value conditions, on any seed set. The predicted loss is exactly none.
- **Too little caught.** On the harmful verdict families together, the guard's wrong answers are more than a tenth of the unguarded binder's, on any seed set. The open-gap family counts here like the others.
- **Too blunt.** On the benign verdict families together, the guard answers fewer than nine in ten of the instances the unguarded binder gets right.
- **No better than silence.** Its coverage on the benign families is not clearly above always-abstain, which is zero.

Any one of these ends this guard. It is then written up as refuted, not repaired inside this study.

## Before a consumer test

Not part of this study, and it needs its own protocol. [The count on the lexical development split](RESULTS.md#is-there-room-on-the-lexical-consumer) says two things that protocol must face. Values there recur across stories, so "a value is a non-recurring token" does not carry over. And an unguarded copy loses two rows for each it gains, so a minimum net gain has to be set beforehand: a guard that almost always abstains would lose nothing and gain nothing. A proposal for the owner: at least 1% of rows net on the development split, with losses no more than a quarter of gains, before any frozen panel is touched.
