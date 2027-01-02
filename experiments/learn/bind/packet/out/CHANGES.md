# Changes after the owner's review

All ten families stay. Three things changed.

## 1. New numbers come from the episode's own hundred

- **Change:** a number that no episode has seen is now drawn from `range(id * 100, id * 100 + 100)` and differs from the episode's five numbers. `fresh(base, count)` in `families.py` draws them with a generator of the episode. `two_transfers` and `random_edits` use it.
- **Reason:** erratum to the brief. The old rule, `id * 100 + 300` upwards, lies in the hundred of episode `id + 3`, so a new number could equal one of that episode's numbers.

## 2. `random_edits` has a third label, `ambiguous`, and gives a reading wherever there is exactly one

- **Change:** the old rule marked every edited episode whose words were disturbed as "abstain". A fixed reader now labels each episode:
  - one reasonable reading: its answers are given, and the episode is benign or harmful as before;
  - several reasonable readings, or a form the reader does not know: `ambiguous`, reported and not scored.
- **Change:** `None` is left in one scored case only, `A B the C`, which has no verb and no marking word and so no reading at all.
- **Change:** newly given readings are:
  - `X` in the place of one role: benign, the transfer with `X` in that role;
  - a word said twice in a row, a form of `untaught_statement`, or a word deleted that the transfer can be read without: harmful, the transfer;
  - giver or recipient deleted: harmful, the role still stated keeps its ±1, as in `missing_role`;
  - the object deleted where words still mark the other two roles: harmful, all 0.
- **Reason:** a correct reading must never count as wrong. Under the old rule a learner that read `A handed the the C over to B` as the transfer was charged for it, and a learner that abstained was not.
- **Effect at seed 7, 60 episodes of each construction:** 37.5% benign, 9.6% harmful, 52.9% ambiguous. Under the old rule the same episodes were 37.5% benign and 62.5% harmful.

## 3. `restated` stays benign, with the reason written down

- **Change:** none to the episodes or the answers. `FAMILIES.md` now gives the reason.
- **Reason:** the correct answers are the same whether the two statements mean one transfer or two. An answer is +1 if p received q and −1 if p gave q away; it has no value for "twice". If A gave C to B twice, C went back in between without being stated, and B still received C and A still gave it away. So (B, C) = +1 and (A, C) = −1 under both readings.

## Not changed

`no_article` stays benign, `missing_role` keeps 0 for the absent role, and the three padding families stay, as the owner decided.
