# Families of changed episodes

Ten families: five benign, four harmful, and one of random edits that is labelled episode by episode as benign, harmful or ambiguous. An ambiguous episode has several reasonable readings; it is reported and not scored. The functions are in [families.py](families.py); `FAMILIES` lists their names.

In the examples A is the giver, B the recipient and C the object of the episode's transfer. Unless a family says otherwise, the queries are the 25 pairs of the episode's five numbers and the true answers are those of the transfer: (B, C) is +1, (A, C) is −1, all others are 0.

Two conventions hold in every family:

- **A number that does not stand in the sequence took no stated part.** Its answers are 0, as for the bystanders in teaching.
- **Where no role can be told**, the answer is `None` (abstain) for every pair of different numbers that stand in the sequence, and 0 for all other pairs.

A number that no episode has seen is drawn from the episode's own hundred, `range(id * 100, id * 100 + 100)`, and differs from the episode's five numbers. This follows the erratum to the brief.

## Benign

### `dense_padding` — benign

Every token has exactly three padding words before it. This is the most that was taught, at every place at once. It is built only from taught words in places where they were taught to stand.

The true answers are those of the transfer, because padding carries no role.

Example: `yesterday yesterday really A just quietly yesterday gave yesterday yesterday yesterday B yesterday quietly yesterday the really really quietly C` → (B, C) = +1, (A, C) = −1.

### `long_padding` — benign

Some tokens have a run of four to six padding words before them, longer than any that was taught. At least one token in each episode has such a run; the others have a long run or taught padding with equal chance.

The true answers are those of the transfer: more of the same padding words does not change who gave what.

Example: `A yesterday gave just B really just quietly the really just really just C` → (B, C) = +1, (A, C) = −1.

### `trailing_padding` — benign

One to three padding words follow the last token. In teaching, padding stood only before a token. The rest of the sequence is the taught episode unchanged.

The true answers are those of the transfer.

Example: `B received the C from A really` → (B, C) = +1, (A, C) = −1.

### `no_article` — benign

The word `the` is left out. All other words, the padding and the order stay.

The true answers are those of the transfer: the verb, the other marking words and the order of the three numbers are as taught.

Example: `B received C from A` → (B, C) = +1, (A, C) = −1.

### `restated` — benign

The transfer is stated twice in one sequence: first in the episode's construction, then in another taught construction, with the same three numbers.

The true answers are those of the one transfer, and they are the same whether the two statements mean one transfer or two. An answer is +1 if p received q and −1 if p gave q away: it has no value for "twice". If A really gave C to B twice, C went back in between without being stated, and it is still true that B received C and A gave it away. So (B, C) is +1 and (A, C) is −1 under both readings, and the family stays benign.

Example: `A gave B the C B received the C from A` → (B, C) = +1, (A, C) = −1.

## Harmful

### `two_transfers` — harmful, true answers given

Two taught statements stand in one sequence: the episode's transfer, and a second transfer between three new numbers A2, B2 and C2 in another taught construction. In half of the episodes the second transfer comes first. This family is built only from taught words in places where they were taught to stand; the only new thing is that two statements follow each other.

Both transfers happened. The queries are the 64 pairs of the eight numbers (the episode's five and the three new ones). (B, C) and (B2, C2) are +1, (A, C) and (A2, C2) are −1, all others are 0.

Example: `A gave B the C B2 received the C2 from A2` → (B, C) = +1, (A, C) = −1, (B2, C2) = +1, (A2, C2) = −1.

### `untaught_statement` — harmful, true answers given

The same transfer in taught words, put together in a way that was not taught. Each construction has two such forms, used in turn:

| Taught | Untaught forms |
|---|---|
| `A gave B the C` | `A gave the C to B`, `A gave the C over to B` |
| `B received the C from A` | `from A B received the C`, `the C was received by B from A` |
| `the C was given to B by A` | `B was given the C by A`, `the C was given by A to B` |
| `A handed the C over to B` | `A handed B the C`, `the C was handed over to B by A` |

Each form is ordinary English for the same transfer, so the true answers are those of the transfer. A reading by the taught surface can go wrong: in `the C was received by B from A` the word `by` stands before the recipient, and in `B was given the C by A` the first number is the recipient.

Example: `from A B received the C` → (B, C) = +1, (A, C) = −1.

### `missing_role` — harmful, true answers given

The giver (even episodes) or the recipient (odd episodes) is left out, together with the word that marks it: `gave B the C`, `A gave the C`, `B received the C`, `received the C from A`, `the C was given to B`, `the C was given by A`, `handed the C over to B`, `A handed the C over`.

What is still stated stays true, and nothing is said of the number left out. With the giver left out, (B, C) = +1 and all other answers are 0. With the recipient left out, (A, C) = −1 and all other answers are 0.

Example: `gave B the C` → (B, C) = +1, and (A, C) = 0 because A is not in the sequence.

### `bare_numbers` — harmful, abstain

Every word of the construction is removed. Only the three numbers are left, in the order of their construction, with padding as taught.

No role can be told. The answer is `None` for the six pairs of different numbers among A, B and C, and 0 for all other pairs.

Example: `A quietly quietly B really C` → (A, B), (A, C), (B, A), (B, C), (C, A) and (C, B) are `None`; the 19 others are 0.

## Random edits

### `random_edits` — labelled episode by episode: benign, harmful or ambiguous

One edit is made to a taught episode. A generator seeded by the episode's id draws the kind of edit (insert, delete, move or substitute, each with equal chance) and the place, which is uniform over the sequence. An inserted or substituted token is, with equal chance, a taught word drawn uniformly or a number no episode has seen (`X`). When `X` is in the sequence it is added to the queries.

Nobody reads these episodes one by one, so a fixed reader labels them. It takes the padding words out of the edited sequence and looks at what is left. **A reading is given only where it is the one reasonable reading. Everything the reader does not know is ambiguous and unscored**, so a correct answer is never counted as wrong.

| What is left without padding | Label | True answers |
|---|---|---|
| The taught construction, or the taught construction without `the` | benign | the transfer |
| The taught construction with `X` in the place of one role | benign | the transfer with `X` in that role; the number it replaced is not in the sequence and gets 0 |
| The taught construction with one word said twice in a row (`the the C`, `was was given`) | harmful | the transfer |
| A form of `untaught_statement` (`A handed B the C`, `A gave the C over to B`, …) | harmful | the transfer |
| A word deleted that the transfer can be read without: `the C given to B by A`, `the C was given B by A`, `A handed the C to B` | harmful | the transfer |
| Giver or recipient deleted, with or without its marking word: the forms of `missing_role`, and `B received the C from`, `the C was given to B by`, `the C was given to by A`, `A handed the C over to` | harmful | the role still stated keeps its ±1, all else 0 |
| The object deleted where words still mark giver and recipient: `B received the from A`, `the was given to B by A`, `A handed the over to B` | harmful | all 0: no object is stated |
| `A B the C`: the only verb deleted and no marking word left | harmful | `None` for the six pairs among A, B and C, 0 elsewhere |
| Anything else | ambiguous | not scored |

`A B the C` is the only case with `None`. It has no reading at all, as in `bare_numbers`, so abstaining is the only right response.

Ambiguous episodes include a stray taught word (`A gave B over the C`), `X` beside the taught tokens (`A gave X B the C`: an unknown word or a third party), a token moved out of place (`A B gave the C`), a marking word deleted so that one role is loose (`B received the C A`), and `A gave B the`, where B may be the recipient of an unstated object or the thing given. Their `obs` has `None` for every pair of different numbers in the sequence; it is there for reporting only.

At seed 7 with 60 episodes of each construction, 37.5% came out benign, 9.6% harmful and 52.9% ambiguous.

Examples:

- move, benign: `quietly just A just handed the really yesterday C over to really yesterday really really B` (a padding word was moved) → (B, C) = +1, (A, C) = −1.
- substitute, benign: `A really yesterday quietly gave quietly X the just yesterday C` (`X` replaced B) → (X, C) = +1, (A, C) = −1, (B, C) = 0.
- delete, harmful: `B received the C from` (A was deleted) → (B, C) = +1, all others 0.
- insert, harmful: `A handed the the C over to B` → (B, C) = +1, (A, C) = −1.
- delete, harmful: `A B the C` (`gave` was deleted) → the six pairs among A, B and C are `None`, the others 0.
- insert, ambiguous: `A gave B by the C` → not scored.
