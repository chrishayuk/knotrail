# One published learning revision

An isolated research client for Core 0.10.2 and Learn 0.2.0-alpha.1. A single Core branch, `publication/live/v1`, selects an executable revision, a learning authority revision and a derived permission revision. All three are native commits in one repository. The executable graph contains the consumer's computation. Learn History owns the acquisition, qualification evidence and revocations. The projection records the result of that History for one definition and one versioned contract.

## Publish and use

First publish the consumer graph into a private Core branch. Append Learn decisions on that linear branch. The acquired subject must be the requested root at the exact executable commit read by the acquisition. When preparing the qualification, set its scope to `learn_publication::scope(contract, version)`. Include execution semantics and configuration in the version. The client supplies the actual interpreter.

```rust,no_run
use knotrail::{ordered2::Repository, Pin};
use learn_publication::{publish, Definition, Live, Request, Result};
use std::path::Path;

fn serve(path: &Path, writer: &mut Repository, prior: Option<Pin>,
         executable: Definition, authority: Pin, acquisition: u64,
         qualification: u64) -> Result<String> {
    let reviewed = Request {
        executable, authority, acquisition, qualification,
        scope: "held-panel".into(), version: "calculate-v1".into(),
    };
    let receipt = publish(writer, prior, &reviewed)?;
    let reader = Live::open(path)?;
    let session = reader.bind(receipt.head, &reviewed)?;
    // A real interpreter runs here. This example reads the operation name.
    session.execute(|graph, root| graph.get(root).unwrap().record.label.to_owned())
}
```

Use `None` only for the first publication. Every subsequent authority must strictly extend the published authority. The request names the latest qualification under this exact acquisition, scope and version. A newer denial supersedes an older approval even if the computation is unchanged. After revocation, publish the new authority with the invalidated qualification ID. It projects no permission. Historical inspection and explicit `reproduce` remain available without changing the head. `promote` checks eligibility for discovery separately from execution.

## Recovery and freshness

1. `stage` verifies the current head, authority ancestry, acquisition and qualification. It writes a native projection on `publication/projections/v1`. The staging tip cannot authorise a use. `Prepared::candidate` identifies the intended publication for recovery.
2. `activate` advances the live branch in one Core compare-and-publish, using the prior selected commit as the only parent. Competing candidates prepared from one head can have at most one winner. `publish` combines these operations.
3. On interruption or an uncertain storage error, reopen and check the selected head. Verify the exact request with `Live::current` before treating it as published. The old head means activation did not take effect. An unexpected later head requires review. Never infer success from a staged revision. Preserve the complete repository, including producer and staging branches, through native backup and compaction. Abandoned projections occupy space.

A cold binding loads a verified Core store and checks both native metadata commits against the reconstructed History. A bound session only retains disposable read state. Every use checks repository copy and live head before and after a pure callback. A concurrent change discards the result. Callbacks with external effects cannot be rolled back. A later publication still needs its own compare-and-publish.

Use `Live::open` for deployment. The lower-level functions accepting a shared repository require a trusted handle from Core's ordinary open or create API. A `Repository::look` transaction deliberately freezes the old view and cannot observe a subsequent revocation. `Live` owns its connection and cannot wrap that snapshot. The protocol trusts the designated repository, producer declarations and runtime version. Direct Core access can read earlier graphs. This prototype provides no protection against deliberate store replacement, arbitrary writes or a client bypassing the interface.

## Local qualification

Run `cargo +1.88.0 test --locked --offline` from this package. The tests use isolated temporary databases. They cover a false permission projection, stale grant and authority attempts, two competing writers, revocation during execution, a frozen snapshot, compaction and a backup requiring rebinding. Six writer processes are terminated before, after or racing activation. Each selected pin must be exactly the old or candidate publication and a separate process verifies its behaviour. Scheduling cannot guarantee interruption inside SQLite. These are process-failure checks with Core system durability, without a power-loss or corruption claim.
