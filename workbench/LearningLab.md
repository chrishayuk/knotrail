# Learning Lab recording v1

An experimental, read-only JSON projection. Use [the sample](Fixtures/learning.json) as a complete example. Every experiment owns its evaluator, the meaning of its observations and the evidence for its decisions. Workbench compares results and draws the relationships the producer records. No plugins, network requests, external files or executable rules are required.

## Export a recording

Use UTF-8 JSON with integer `version` 1, a `title`, a `source` identifying the experiment and its provenance, and an array of `histories`. Include the producer version, whether results were replayed and any sampling limits. A history has a string `id` and three arrays.

| Array | Contents |
|---|---|
| `revisions` | Baseline followed by successive revisions of a single lineage. Each has an `id` and `evidence` describing the producer's reason for the revision. |
| `panels` | Each has an `id`, `evidence` describing the evaluation protocol, and a fixed array of `capabilities`. Use separate panels for separate populations. |
| `conflicts` | Paired observations from an intervention or comparison. Use an empty array if the experiment recorded none. |

Each capability has an `id`, an `observation` string and an array of Booleans called `held`. Include one judgement per revision, in the same order, including the baseline. The optional `decisions` array contains one string per revision. A producer can supply a multiline plain-text rendering of a state. Keep the case identity and evaluation criterion fixed. Omit incomplete cases and disclose the exclusion. Never encode an unknown answer as a failure or manufacture individual histories from totals.

Each conflict has an `id`, a shared `address`, `evidence`, and two objects, `gain` and `loss`. Each object contains three strings, `observation`, `before` and `after`. Describe the comparison, its scope and any causal test in the evidence. Proposal IDs and revision IDs are independent. No match between them is inferred.

## Read the measurements

- A false-to-true transition is acquisition on the first observed success and recovery on subsequent returns. True-to-false is loss. The baseline says only whether the capability was present.
- Step counts sum every transition for every history, panel and capability. Endpoint counts compare the first and last revisions of each history. The difference between step gains and endpoint gains equals the corresponding difference in losses. Each cancelled pair is two changes to the same case. A case can contribute multiple pairs.
- A revision qualifies for the first panel count if any one panel gains at least one capability and loses none. The second count also requires no loss on any other panel. Other panels may be unchanged. Both count a revision once per history. Neither establishes generalisation or statistical independence.
- The header always covers the entire recording, including hidden cases. The selected panel's change compares the current revision with its immediate predecessor. A recorded result remains the producer's assertion. Workbench checks shape and alignment and performs no independent evaluation.

## Limits

A regular file may contain up to 16 MiB. IDs are nonblank strings up to 128 UTF-8 bytes and unique within each sibling array. Include 1–128 histories. Each has 2–256 revisions, 1–128 panels and up to 10,000 conflict pairs. Each panel contains 1–10,000 capabilities. The list previews the first 24 results. Select a capability for its full scrollable timeline. Loading and summarising a recording take work proportional to the input and the number of recorded judgements. The decoded recording stays in memory until replaced or closed.
