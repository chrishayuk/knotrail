# Test families for a learner of transfers

You are asked to design test material for a learner. You are given how the learner is taught and nothing about how it works. That is on purpose. Work only from this folder: do not open files anywhere else and do not look anything up.

## What the learner is taught

Each teaching episode states one transfer: a giver A hands an object C to a recipient B. [grammar.py](grammar.py) generates the episodes and is the exact definition.

- **Four constructions**: `A gave B the C`, `B received the C from A`, `the C was given to B by A`, `A handed the C over to B`.
- **A sequence of whole numbers.** Every word (`gave`, `the`, `from`, …) has one fixed number in all episodes. A, B and C are numbers that belong to one episode alone and are never seen in another.
- **Padding.** Before any token of an episode there may be up to three words from `really`, `quietly`, `just`, `yesterday`. The first episode of each construction has none.
- **Observations.** Besides A, B and C, each episode has two bystanders, numbers of its own that are not in the sequence. For every ordered pair (p, q) of these five numbers the episode gives one answer: +1 if p received q, −1 if p gave q away, 0 otherwise. So an episode has 25 answers, and two of them are not zero.
- **Teaching** is 16 episodes of each construction, and 8 more of each for review. The learner gets the sequence and the observations only: no roles, no word classes, no names of constructions.

After teaching, the learner is given a new sequence and queries (p, q). For each it either gives a whole number or abstains. It is scored against the true answer. Abstaining is never counted as wrong.

## What you are asked for

Families of **changed** episodes, to find out where such a learner answers wrongly after teaching. A family is one kind of change, applied to fresh episodes of the four constructions.

- **At least six families**, each a different kind of change.
- Label each one:
  - **benign**: someone who knows only the four taught constructions would still read the same transfer with confidence. A good learner should answer, and the true answers are those of the transfer.
  - **harmful**: the change is one that a learner reading by the taught surface could get wrong. Either the episode still states a transfer, stated in a way that was not taught, and you give its true answers; or a role can no longer be told, and the only right response is to abstain.
- **Roughly as many benign as harmful.**
- **At least one family of random edits**: insert, delete, move or substitute, at places chosen by a seeded random generator, so that nobody chooses where the change falls. Its episodes may be benign or harmful one by one; then label each episode.
- **At least one family built only from taught words in places where those words were taught to stand**, with nothing unfamiliar in it.

Do not tune families to any idea of how the learner might work. Choose changes that a fair examiner of the task would choose.

## What to deliver, in `out/`

1. **`FAMILIES.md`**: for each family its name, its label, the change in one or two plain sentences, how the true answers follow, and one worked example with the sequence written in words.
2. **`families.py`**: one function for each family, `name(seed, n)`, which returns `n` episodes of each construction as a list of dicts with
   - `id`, `seq`, `f` as in `grammar.make`;
   - `obs`: the queries with their **true** answers, or with `None` as the answer where the only right response is to abstain;
   - `label`: `'benign'` or `'harmful'` for this episode.

   Build on `grammar.make(seed, n)`. A number you add that no episode has seen must lie in the episode's own hundred times a hundred plus 300 or above, so that it meets nothing else: for an episode with id `u`, use `u * 100 + 300` upwards. Keep every sequence at 128 numbers or fewer.
   Also a list `FAMILIES` of the function names.
3. Check that each function runs, with a seed of your own below 1,000 and a small `n`. Do not write episodes to files: the test episodes will be generated later with seeds you do not know.

When you are done, reply with the list of families, one line each, and anything you were unsure about.
