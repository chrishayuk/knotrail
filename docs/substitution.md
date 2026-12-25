# Transactional computational substitution

**Experimental v0.5 work on ordered2.** Available with the `compute` and `sqlite` features. The [spreadsheet example](../examples/substitute.rs) uses the existing computational session and repository. There is no separate evaluator or service.

```sh
cargo run --locked -p knotrail --all-features --example substitute
cargo test --locked -p knotrail --all-features --example substitute
cargo test --locked -p knotrail --all-features --test substitution
```

A sheet adds two references to the same cell. A replacement that reads just one reference agrees at zero and fails at seven. Doubling the first reference passes the panel because both references point to the same input. The two connections retain their distinct identities. Repointing one later can invalidate the result. This contract covers the three observations, with no claim about arbitrary later edits.

## Publication protocol

1. Pin a branch head. Supply a nonempty set of existing occurrences. Knotrail reads both directions of the cut. Each crossing records owner, input slot, edge ID, target and output port. Resolve weights, roles and properties against the pinned graph.
2. Stage a child in a private store. The first profile permits body replacement and internal edge replacement. It refuses crossing edits, insertion, deletion, unknown IDs and unchanged state. The external connection list must survive exactly. Type and domain compatibility remain consumer checks.
3. Evaluate both graphs using a fresh session each time. Keep the input history, operation version, budgets, schedule and intervention panel fixed. Return owned evidence such as output bits, causes, traces, timing and failures. Any evaluation error stops publication. Consumer callbacks must isolate their own side effects.
4. Apply a consumer predicate. A negative verdict returns both captures without writing a candidate. An affirmative verdict uses the existing SQLite publication transaction. A concurrent branch advance refuses the stale publication. There is no writer lock during evaluation. On a database error, reopen and check the actual head.
5. To roll back an accepted replacement, pass its pin and original parent to `rollback`. The engine computes inverse edits from stored declarations, verifies the reconstructed state identity and publishes a compensating child. Both earlier revisions remain accessible. Rollback changes the history even when graph state is identical.

## Limits and remaining work

The prototype loads a verified repository per trial and copies the staged segment. It does not bound whole-repository admission or persist the comparison alongside the commit. Keep the evidence and the consumer's versioned acceptance contract externally. After a failed trial the candidate pin alone cannot reconstruct the discarded graph. Replacing a region with a different shape needs an explicit port correspondence and ownership checks.

Execution success, equality on a panel and eligibility to release resources are distinct decisions. No data is reclaimed. Before releasing anything, account for retained branches, historical replay, pinned readers, cached evidence, active trials and rollback. Unknown ownership must block release.

## Substitution Inspector proposal

Show pinned original and candidate revisions side by side. Align uses by edge ID and display slot changes, repeated inputs and output ports. Compare consumer captures at each observation, showing the first disagreement, execution costs and the contract used. Distinguish a negative verdict, a runtime refusal, a lost publication race and a committed revision. Display unobserved evidence explicitly. The native UI should consume these records through Rust. Publication and rollback stay in the engine.
