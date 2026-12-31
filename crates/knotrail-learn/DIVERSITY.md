# Discovery diversity in the 0.2 preview

**The 465 versus 774 signature comparison doubles the candidate allowance.** The finite INVENT-006 study shows how much the result changes with search order at the same allowance. It supplies no rule for deleting a definition.

## Reading the comparison

[The experimental module](src/diversity.rs) takes two catalogues. Each names a root and alternatives by Core commit and node, an ordered population including the signature panel, a search protocol, and an allowance unit. Each available alternative has an optional execution declaration and a separate promotion grant. The grant records its allowance. A zero allowance with a grant is distinct from withholding that grant. Reachability alone confers neither permission.

`compare` validates case order and identity through `qualify`. A measured miss scores zero. A missing measurement is excluded from scored pairs and reported in the coverage fields. `common_matches` excludes shared misses. Improvements and degradations retain gross matches gained and lost. A match describes a discovery opportunity. Publication, future execution and generalisation require further evidence.

Signature overlap is unknown without an independently reported exact union. Supplying one asserts that the producer combined the same two catalogues without generating additional interactions. The checks require a common root, population, protocol, execution declarations, disjoint grants with unchanged allowances, complete task coverage and a task union consistent with both inputs. The implementation rejects impossible cardinalities. The producer still owns the accuracy of these declarations, the definition pins, and the signature semantics.

## Original INVENT-006 receipts

From this crate, with dependencies cached, run the following. The example takes the directory containing the original `offspring.json` and `futures.json`. It verifies their SHA-256 digests and reads them without modifying the originals. Unit tests require no external data.

```sh
cargo +1.88.0 test --offline --locked --test diversity
cargo +1.88.0 run --offline --locked --example diversity -- "$INVENT006_RESULTS"
```

[The adapter](examples/diversity.rs) follows the study's mapping from each discovery arm to the original native root recorded in the futures receipt. It checks reachability and granted definition IDs against each per-definition search record. The discovery receipts do not state a standing execution permission, so the adapter leaves it unknown. All reported allowances were consumed. The paired comparison uses the 38 original task labels in order, against the positive-only arm.

| Offers | Candidate evaluations | Distinct signatures | Tasks matched | Gained | Lost |
|---|---:|---:|---:|---:|---:|
| Positive | 415,824 | 465 | 24 | 0 | 0 |
| Negative | 415,824 | 563 | 22 | 4 | 6 |
| Both, complete | 831,648 | 774 | 28 | 4 | 0 |
| Both, first halves | 415,824 | 139 | 12 | 0 | 12 |
| Both, eight shuffled halves | 415,824 | 731–745 | 25–28 | 3–4 | 0–2 |

The full search independently enumerated each helper. The adapter checks the search statistics against the two single-helper runs. Inclusion–exclusion gives **254 shared signatures** (465 + 563 − 774), 211 positive-only and 309 negative-only. The receipts provide counts and catalogue fingerprints. They do not identify individual signatures. The shuffled comparisons share the same tasks and library. They have no separate union with the positive-only run.

The execution experiment is separate. Temporarily denying definition 11790 in each of three pinned revisions lost 24 of 56 cases for each split implementation and all 56 for the shared one, at 96 instructions per activation. The reported restorations succeeded. The example reads these original aggregate coverage counts without inventing paired case identities. It audits recorded results and does not replay the underlying experiments.

The preview needs an independent consumer and explicit measurements under its own continuation, demand and cost model before these observations can support a retention decision.
