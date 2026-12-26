# Replacing part of a graph

**Experimental**, with the `compute` feature. Publishing also needs `sqlite`. The API and the stored bytes will change.

A smaller formula, a cheaper model or a program can take the place of part of a graph if whatever reads that part cannot tell the difference. Knotrail checks the shape of a replacement, shows both versions to a contract that you supply and keeps what the contract saw. **You decide what counts as the same.**

```sh
cargo run --locked -p knotrail --example substitute --all-features
```

The [example](../examples/substitute.rs) replaces two spreadsheet cells by one. A first attempt counts an amount once instead of twice. Tried only with an amount of zero it looks right, but one observation is not enough evidence, so nothing is published. With two more it is rejected. The next replacement forgets a discount, and nobody tries one, so it is accepted. When a discount turns up, the recorded trial is repeated with it and fails. The replacement is taken back, and a change made since then stays.

## The steps

| Step | Call | What it settles |
|---|---|---|
| Choose the region | `between`, `boundary` | Which occurrences may change, what they read and who reads them |
| Try a replacement | `trial` in memory, `substitute` on a branch | Whether it fits, and whether the contract accepts it, rejects it or cannot tell |
| Keep the receipt | Published with the commit | What was replaced, by which edits, on what evidence |
| Ask again | `requalify` | Whether the evidence is reproduced, or what a contract with more observations or higher demands concludes |
| Take it back | `ordered2::revert` | The earlier region returns and later work stays |
| Release what it used | `resources` | Whether any commit you keep still needs a file or a weight |

## What fits

A replacement can have any shape: fewer occurrences, more, or the same ones wired differently. It is judged by what it did to the graph and not by how its edits were written.

- Occurrences outside the region keep their declarations and rows, including the order of slots.
- A use that reads the region may read another occurrence or port of it instead. Its identity, slot, weight, role and properties stay.
- The replacement may read only what the region already read. If it needs more, include that in the region.

A replacement can close a cycle through the outside if the region already read something that depends on it. The shape does not show that, because delays are yours to define. `Panel` refuses such a graph when it runs it.

Anything else is a `Misfit` that names the occurrence or use. The trial also lists parts of the replacement that nothing outside depends on.

## Contracts

A `Contract` observes one version at a time and compares what it saw. Its version must identify everything that decides, because a receipt is only comparable with evidence from the same contract.

It reaches one of three verdicts:

| `Verdict` | Means | `substitute` |
|---|---|---|
| `Accepted` | The candidate may replace the original | Publishes the commit and the receipt |
| `Rejected` | The evidence speaks against it | Writes nothing |
| `Insufficient(text)` | The evidence decides neither way | Writes nothing |

The text says what is missing, in your words. It is text so that a stored receipt explains itself without your code. Knotrail keeps it and never reads it. A program that has to act on the reason can work it out from the evidence, as `Panel::gap` does. There is no yes-or-no shortcut, because either answer would be wrong for the third verdict.

`Panel` is a ready-made contract. It runs both versions on the same observations with your operations and compares results after every tick. An operation that refuses ends the trial without a verdict. Name further occurrences in `watched`, for example results in the region that nothing reads.

| `Scope` | Runs | Compares | Use it when |
|---|---|---|---|
| `Graph` (default) | Every operation | Every result outside the region, and what is read from the region | You are not sure |
| `Readers` | What readers of the region need | What is read from the region | Operations depend only on the values and ports they read |

With `Readers`, an operation that audits how its input came about can notice a replacement that was accepted, and a spare part of the replacement that nothing reads is never run.

One difference rejects, however little else was seen. Agreement is only enough if there was something to see. `needed` says in how many ticks each use of the region, and each watched occurrence, must have had a value.

- **Results outside the region do not count.** They are compared, but many of them cannot notice a replacement.
- **Waiting at the same time does not count.** It is agreement that nothing has arrived, and says nothing about the value that will. If one version waits and the other does not, that is a difference. If a use is meant to wait forever, set `needed` to zero, and waiting together is enough.
- **With nothing to compare the evidence is insufficient, whatever is needed.** That is so without observations, or if nothing reads the region and nothing is watched. It used to be a refusal, which left no receipt to ask again with.
- **The same value twice counts twice.** Whether observations differ enough from each other is for you to judge, in your own contract.

**A panel covers its own observations and nothing else.** Two versions can agree on every number so far and differ after the next one, because an operation can read earlier ticks. Put the longest history you have into the panel, and requalify when something new turns up.

## Publishing

`substitute` publishes the commit and its receipt in one transaction. Anything that is not accepted writes nothing, and `Receipt::keep` stores the receipt of such a trial if you want it. One with insufficient evidence can be asked again with `requalify` when there is more. No lock is held while the contract observes. If the branch moves meanwhile, the proposal is refused.

A receipt holds the edits, so the candidate of any trial can be built again and gets the same identity. Backups and compaction keep receipts.

Receipts are written in format 2, which can hold the third verdict and ends with a digest that shows damage. The digest does not show who wrote it. Receipts in format 1, from v0.6.1 and before, are still read and keep the verdict that they recorded. Earlier versions cannot read format 2. `Panel` judges differently now, so its version is another one, and requalifying an old receipt with it is a new judgement and not a reproduction.

## Taking it back

`revert` applies the opposite of one commit to the current head. Directly after the commit it restores the exact earlier state. After later changes it keeps them, and names a conflict if one touched the same occurrence or row or needs what would go. History only grows. The new commit is a valid graph and not yet a qualified computation, as after any [merge](ordered2.md#edits-branches-and-merges).

## Releasing resources

Being accepted, being published and being safe to delete are three different things. `resources` lists every resource that the commits you name refer to, on occurrences and on uses. Name all heads, all commits you may go back to and all open readers. What is missing from that list can be released. A commit that cannot be read is an error, never an empty answer.

Knotrail deletes nothing by itself.

## Evidence

- 4,000 random proposals are judged as an independent reading of both graphs judges them.
- One occurrence replaces two and two replace one, and three generations of the graph give the same results.
- A delayed difference passes a short panel, fails a longer one and is taken back without losing later work.
- A branch that moves during a trial wins, and neither the commit nor the receipt is there.
- On the graph of a trained QLM model with 28 positions, 36 operations were merged into 18, and every result outside them stayed the same to the bit over 5 ticks. The merged operations still use the model's weights.
- On the same graph, each of 315 learned reads was removed on its own. **308 removals passed a panel of 2 ticks, and 87 of those failed one of 5 ticks.** One of the 87 was published, reproduced after reopening, rejected with the longer panel and taken back to the exact original state. This took one prompt and one later observation, so it says nothing about how many reads the model needs.
- 1,296 small trials, with inputs that arrive or not in every combination, end as a plain recursive evaluation says under each of three demands. So does the panel's verdict on every pair of behaviours of up to two points and two ticks.
- Evidence that is too short becomes enough with another tick, and one more observation then refutes the replacement.
- Receipts written by v0.6.1 keep their verdict, and their evidence is reproduced byte for byte.
- A receipt is refused when cut anywhere, when extended, with any single bit changed or with an unknown verdict. In format 1 a changed bit in the evidence shows only through the repository, which hashes every note.
- An independent review attacked the first version with 25 tests. Its findings are fixed or described above, and the tests for them are part of the suite.

## Not done yet

- No program or smaller model has taken the place of a neural part. The trials on a trained model merged operations and removed reads.
- Each call loads and verifies the whole repository.
- A receipt stores all of its evidence.
- Dependencies that a consumer keeps in its own code are invisible here.
- Panels start from an empty history. They do not continue a live session.
- In the CLI and Workbench you can [try another plan](cli.md#try-a-plan-first) on the history of a live graph. That keeps no receipt.
