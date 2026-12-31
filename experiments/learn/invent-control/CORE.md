# Core handoff · native bulk records

## Updated consumer measurements

The QLM research branch now stores individual native event counts and executes from the graph. I inspected the synthetic and natural timing receipts in the supplied native-lexical directory, without opening the training material or rerunning the consumer. Each point has three trials. MB is decimal, RSS is maximum fit peak, reopening is median. The older ratios in the request refer to an earlier schema.

| QLM panel | Layout | Disk MB | Fit RSS MB | Open ms |
|---|---|---:|---:|---:|
| Synthetic 100k stories | Prior aggregate | 15.05 | 115.87 | 701 |
| Synthetic 100k stories | Native | 112.97 | 692.96 | 2198 |
| Exposed 1k stories, 294,837 keys | Prior aggregate | 17.90 | 85.54 | 197 |
| Same exposed panel | Native | 391.82 | 2327.33 | 3408 |

The consumer reports exact agreement on 18,525,074 held probabilities. Preserve independent evidence identity. The prior aggregate is a diagnostic baseline only.

## Separate Core experiment

[scale.rs](src/bin/scale.rs) uses released ordered2 + SQLite 0.10.2 with Device durability. The fixed shape comes from the earlier 100k case. Story texts, span codes, links and edge distribution are synthetic. No QLM code or documents. Each write and read runs in a fresh process. These are process opens with potentially warm OS caches. The reader loads with Verify::Now, obtains the state, visits every record and outgoing row, counts the edges, edits an individual root and reverses the edit in memory. All six reads per size matched the same state and restored it. Commit pins differ. See [raw results](scale.json).

| Story count | Commit count | Disk MB | Median peak fit MB | Median fit ms | Verified load ms | Full scan ms |
|---:|---:|---:|---:|---:|---:|---:|
| 10k | 1 | 8.59 | 71.89 | 132 | 7.0 | 18.1 |
| 10k | 3 | 8.83 | 59.51 | 144 | 7.4 | 18.3 |
| 100k | 1 | 84.16 | 555.79 | 601 | 50.2 | 202.9 |
| 100k | 23 | 114.81 | 248.20 | 1521 | 80.6 | 206.1 |

At 227,546 nodes and 418,858 uses, batching at 10,000 nodes reduces median peak fit by 55.3% but costs 36.4% more storage and 2.53× fit time. Median publication work grows from 35 to 709 ms across the batch sequence. Single-commit preparation took 468 ms. Opening the repository itself took under 1 ms. Aggregate validation, traversal and consumer reconstruction should be timed separately. The in-memory edit and reversal took under 0.1 ms here on a root with very few relationships. This says little about editing a high-fanout source or durably writing the reversal.

## Engineering decision

Preserve the published graph shape. Multiple visible revisions would change atomicity and history. Evaluate a Core-owned bulk writer with bounded staging, one publication and one logical change set. Compare against the single-commit state and ordered identities, including old pins after reversal. Track memory separately during encoding, staging, validation and publication. Add sequential verified traversal alongside individual row reads, and test failure before and during activation with a concurrent reader. Require the QLM driver to reproduce all probabilities and individual edit semantics on the resulting format before any migration. No Core implementation change here.
