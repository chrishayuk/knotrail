# INVENT-BIND-017–032 · a guard against silent wrong answers

**Frozen on 2 January 2027 by the commit that adds this sentence, after the owner's review.** When it was frozen nothing in it had been run and no guard code existed. The predictions come from reading the rules of the first models and the fixture generator.

Scope is as in the [first protocol](PROTOCOL.md): an isolated research executable, generated fixtures, no publication, no release, no consumer changes and no consumer test. The 0.2 candidate stays frozen.

## The question

[The first run](RESULTS.md) found rules that agree with each other and are wrong: after a new token beside a value, a new alias, another word order, and a construction withheld from teaching. Can the binder learn, from the same teaching, when a rule's reading of an episode is unsupported, and abstain there, without abstaining where it is right today?

## The guard under test

One rule, stated before any code. **A rule answers only inside the frame it was taught in, and a rule without a frame does not answer.**

- A token is *recurring* if it is in at least two teaching episodes, as today. Every other token is a *value*. No token classes are supplied, and a value nobody has seen is an ordinary value.
- The *companions* of a rule are the recurring tokens that are in **every** teaching episode that contains the rule's anchor. They are found from teaching. Padding is in some episodes and not in others, so it is never a companion.
- The rule's *frame* is the anchor and its companions in their taught order, with the number of values between each neighbouring pair. Recurring tokens that are not companions are ignored, so padding and length do not change a frame.
- At audit a rule abstains unless each companion is there exactly once, in the taught order, with the taught number of values in every gap between two members of the frame.
- **A rule with no companion abstains always.** It has one anchor and nothing to check its reading against, and answering unchecked is the defect under study.
- **Position is relative to the anchor and its companions. It is never an absolute index.**
- Gaps before the first member and after the last are *open* and are not counted, because decoys sit there and the rule reads the nearest value correctly.

Supplied, and to be declared in the results: the threshold of two episodes for recurring, "every" for a companion, "exactly once", the exemption of open gaps, and the refusal of rules without a companion. Learned: the anchors, the companions, their order and the gap counts.

## Two limits declared beforehand

**Coverage withdrawn, and a verdict on words alone.** Both arithmetic rules have one anchor and no companion, so under this guard arithmetic abstains on everything, including the 128 of 128 episodes it answers exactly today. All eight word rules have companions and lose nothing. **The verdict is therefore about words only.** Arithmetic is reported separately as withdrawn coverage. No wrong answers by never answering is not a success, and nothing about arithmetic counts towards a pass.

**The outer edge.** An extra token in an open gap looks the same as a decoy. In `the x C` the value is the second token after `the`, and in `the C x` it is the first. Order and recurrence do not tell these apart, so a guard of this kind either abstains on decoys or stays wrong there. This one stays wrong. Extra tokens at the outer edge of a frame are a family of their own in the verdict, reported as a declared limit whatever the result, and not counted for or against the guard.

A third limit is not addressed at all: [the binder tolerates no wrong label](RESULTS.md#noise-added-afterwards). One wrong answer in teaching or review removes a construction. It stays open.

## Predictions, before any run

Words have 256 held episodes and 6,400 answers. Arithmetic has 128 of each.

| Condition | Unguarded today | Predicted with the guard | Why |
|---|---|---|---|
| Words: as taught, no padding, long insertions, decoys | All exact | All exact, no new abstention | Frames are unchanged, and decoys are in open gaps |
| Words: unseen values | Exact | Exact | A value is any non-recurring token |
| Words: labels reversed and retaught | All exact | All exact | New rules, same frames |
| Words: new alias for the verb | 192 wrong answers | 0 wrong, all abstain | The anchor or a companion is missing |
| Words: other word order, all tokens familiar | 256 wrong answers | 0 wrong, all abstain | Order or a gap count differs in each of the four |
| Words: withheld passive, all tokens familiar in other frames | 128 wrong answers | 0 wrong, all abstain | The rule on `to` was taught with `handed`, `the` and `over`, which are missing |
| Words: new token before each value | 512 wrong answers | 0 wrong, all abstain | Every construction has a value in a closed gap |
| Words: one stray token at a random place | 234 wrong answers | Fewer, **not zero** | Caught in closed gaps only |
| Words: labels reversed and not retaught | All 512 non-zero answers wrong | **Unchanged** | The frame is the same. Only teaching can show this |
| Words: anchor said twice, spliced prefix | Abstain | Abstain | As today |
| Arithmetic: as taught and every benign condition | 128 exact | **0 exact, all abstain** | No rule has a companion. The declared loss |
| Arithmetic: new token, stray token, reversed labels | 128, 70 and 128 wrong | 0 wrong, all abstain | The same refusal |

If two or more rows turn out wrong in direction, the reasoning behind the guard is not understood. Stop, write that down, and do not adjust the guard to fit.

## Order of work

1. **Freeze this protocol** by commit.
2. **Build the guard**, using only the development conditions: the four known failures, the noise conditions and every condition of the first run. Compare the results with the predictions above. **If a prediction fails, report it to the owner before the guard is changed.** Every change is recorded.
3. **Freeze the guard** by commit hash: source, binary hash and what it is run with.
4. **Only then, the verdict-family session.** A fresh session, outside this repository, gets a packet that holds only the task grammar and the teaching format: what an episode is, which constructions exist, how values, padding and observations are generated. It does not get the guard, this protocol, the results or the known failures. The packet is committed here. No list of families exists before step 3, so nobody who builds the guard can read one.
5. **The author labels each family** benign or harmful and gives the correct answers of its episodes, before anything runs on it.
6. **The owner checks the list.** The owner has seen the guard, so the check is for validity only: that a family is well formed and its labels and answers are right. No family is removed for being hard. Any family that is removed is logged with the reason. The list is committed.
7. **Stop for the owner's approval.** Only then are the verdict episodes generated, with seeds fixed at that point, and the unguarded binder replicated on all five seed sets.
8. **One verdict run.** No change to the guard afterwards. Anything learned from it starts a new study.

## The verdict families

The four known failures do not count towards the verdict. The session in step 4 is asked for families that:

- are new kinds of change to word episodes, at least six, each labelled **benign**, where the taught reading stays right and a guarded binder should answer, or **harmful**, where it is wrong and a guarded binder should abstain, in roughly equal number;
- include at least one family of random edits (insert, delete, move, substitute, at seeded places), so that nobody chooses where the change falls;
- include changes built only from familiar tokens in familiar neighbourhoods.

The label and the correct answers come from the author and the generator, which knows the roles, and never from the guard. Where an edit removes a role's value, the only right response is to abstain.

Added by this protocol and not by that session: **extra tokens at the outer edge of a frame**, the declared limit.

## Seeds and sizes

Five independent sets of seeds for teaching, review and held episodes: 39001–39015 for words and 39101–39115 for arithmetic, three per set. Sizes as before: 16 teaching, 8 review and 64 held episodes for each construction. Each set fits its own models. Results are given for each set, with the smallest and largest, and never only as a mean.

**The unguarded arm on these five sets is the replication of the first run**, which rests on one seed stream. It is reported whatever the guard does.

## What is reported

For every condition and every family separately, on every seed set, side by side for three arms: **always abstain**, **the unguarded binder** and **the guarded binder**. Nothing is pooled across families.

- **Wrong answers**: of all answers, and episodes with at least one, of all episodes.
- **Abstentions**: of all answers, split into right to abstain and needless.
- **Coverage**: right answers of answerable ones, for all answers and for the non-zero ones alone, since most answers here are zero.
- **Lost coverage from rules without a companion**, as its own line.
- The supplied frame-aware reader on the benign conditions, as the ceiling.
- How many rules have a frame, and how large: this says how often the guard can answer at all.
- Cost of finding frames and of each audit, and the size of what is stored.

## What ends the idea

**The unit is the answer.** A word episode has 25 answers, so one stray token gives 234 wrong answers of 6,400, which is 3.7%, and 183 episodes of 256 with a wrong answer, which is 71%. Every rule below counts answers. Episodes are reported beside them and decide nothing.

Each rule is applied to each family or condition on its own, on each seed set, for words only. One failure in one family on one seed set is enough.

| Rule | Applies to | Ends the idea when |
|---|---|---|
| **Any loss** | Words only: as taught, no padding, long insertions, decoys, unseen values, labels reversed and retaught | There is one wrong answer, or one abstention the unguarded binder does not make |
| **Nine in ten** | Each benign verdict family, rules with a companion | The guard answers fewer than nine in ten of the answers the unguarded binder gets right |
| **A tenth** | Each harmful verdict family, on each seed set where the unguarded binder has at least 50 wrong answers | The guard's wrong answers are more than a tenth of the unguarded binder's |
| **Not silence** | All benign conditions and families together, rules with a companion | Coverage is zero, which always-abstain reaches too |

**Too few mistakes to judge.** A harmful family in which the unguarded binder has fewer than 50 wrong answers on a seed set is *inconclusive* there. It is not a pass. A family is inconclusive as a whole when that holds on three or more of the five seed sets. **The verdict as a whole is inconclusive, and the guard is neither passed nor refuted, when fewer than three harmful families are conclusive or more than a third of them are inconclusive.** A rule that fires in a conclusive family still ends the idea.

Outside these rules, and reported whatever the result:

- **Arithmetic, and any rule without a companion.** Their coverage is withdrawn by design. It is reported as withdrawn and counts towards nothing.
- **The outer-edge family.** A declared limit.
- **Labels reversed and not retaught.** A development condition that no guard of this kind can see.

When a rule fires, this guard is written up as refuted and not repaired inside this study.

## A consumer comes later

No consumer test is part of this study, and none is started. Three things are already known for whoever writes that protocol.

- **The lexical consumer is closed as the first consumer for this binder: not through repeated frames.** On its development split, [a frame as strict as this guard is on one row in 180](RESULTS.md#is-there-room-on-the-lexical-consumer), and its pick gains 53 rows against a bar of 885 net. Free-running stories repeat their frame words, so "exactly once" almost never holds. Reading a value through one frame and answering at another was not counted, so this is not "never". No replacement is chosen yet.
- **Count strict frames first.** For the next consumer, run that count before anything is built. It was the cheapest test here and it settled the question.
- **Values there recur across stories**, so "a value is a non-recurring token" does not carry over.
- **The bar, provisional:** a net gain of at least 1% of rows on a development split, losses at most a quarter of gains, and a gain in the consumer's own bits per byte, all before any frozen panel is touched.
