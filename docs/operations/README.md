# Fundamental operations

**Can a wire change without either power plant running again?** Start with [update](update.md), then [trace](trace.md) to check your prediction. Compare [a pending observation](observe.md) with [a reopened session](reopen.md). Both record zero calls, but only one already has an answer.

## Read the grid

North (1) → East (4) → Town (6). South (2) → West (5) → Town (6). Reserve (3) supplies East only when ordinary supply falls below 50. The application defines this rule. The engine follows the declared inputs.

Follow supply arrows downstream in the inspection snapshot. In the execution graph, a consumer holds its inputs in order, so Town reads East first and West second. Three extra delayed reads connect plants to their own previous tick.

In [Workbench](../../workbench/README.md), choose **Learn → Grid operations**. A blue outline selects a node. Green marks activation, amber marks execution, red flags low supply, grey marks unchanged or pending values and purple identifies a branch. Read the labels too. “Not examined” means this step left a node alone. “Same cause” means the engine checked its inputs and found no reason to run it again. “Remembered” retrieves an earlier result from memory. “Recalled” retrieves a saved result after reopening. A dashed line is on standby.

## Predict the next result

Run the [Rust example](../../examples/incremental.rs) with `cargo run --locked -p knotrail --example incremental --all-features`. The table counts operation calls across all ticks. Each row records a step in the example. The West edit starts a second session at the original inputs.

| Step | Tick | Town | Calls | Graph root prefix |
|---|---:|---:|---:|---|
| Run computation | 0 | 129.6 | 6 | `128913e14` |
| Change a weight | 0 | 138.6 | 1 | `d230754df` |
| Fail North | 1 | pending | 0 | `d230754df` |
| Demand Town | 1 | 92.7 | 5 | `d230754df` |
| Reopen | 1 | 92.7 | 0 | `d230754df` |
| Correct the past | 1 | 99.9 | 5 | `d230754df` |
| Remove override | 1 | 92.7 | 0 | `d230754df` |
| Compare branches | 0 | 132.8 | 2 | `caa833ded` |
| Merge edits | 0 | 141.8 | 1 | `b730d797c` |
| Restore original | 0 | 129.6 | 0 | `128913e14` |

Each pair in the Rust run list is [tick, node ID]. It records which calls ran, without claiming a parallel completion order.

A tick records inputs. A commit records a graph revision. The same graph root can yield different answers at different ticks. The short root shown here is for display only.

## Find an operation

This preview includes traversal, ordered1 snapshots, bounded queries and the journal. The six-node execution example uses experimental ordered2 and compute features. Operations that wait or edit the graph use the same features and a different story, a [small shop](../cli.md#run-a-graph-that-waits-and-changes) that you can run from the command line. Substitution lives on a separate research branch. A general visual editor for these experiments is planned. This guide and its recordings require the tutorial checkout.


### Create

- [Node](node.md) — Give a component a place in the graph.
- [Edge](edge.md) — Connect two occurrences without losing the reason for the connection.
- [Property](property.md) — Store a fact with its units.
- [Identity](identity.md) — Keep the name of a connection across a change.

### Navigate

- [Traverse](traverse.md) — Follow supply from North through East to Town.
- [Expand](expand.md) — Open one outgoing row and stop after the first hop.
- [Reverse](reverse.md) — Find suppliers by starting at the consumer.
- [Filter](filter.md) — Test the endpoint without pruning intermediate stations.

### Query

- [Match](match.md) — Ask for a typed connection rather than every neighbour.
- [Project](project.md) — Return just the number of incoming FEEDS paths.
- [Inspect](inspect.md) — Check which graph supplied the result.

### Mutate

- [Insert](insert.md) — Add a new target so a rerouted build can finish.
- [Update](update.md) — Change the contribution of East without changing its supplier.
- [Remove](remove.md) — Withdraw an earlier correction while keeping the graph intact.
- [Repoint](repoint.md) — Redirect one link while retaining its occurrence ID.

### Persist

- [Snapshot](snapshot.md) — Freeze supply directions for offline inspection.
- [Commit](commit.md) — Prepare a child revision before advancing a branch.
- [Reopen](reopen.md) — Open the saved session in a fresh process and request Town again.
- [Verify](verify.md) — Check stored data before trusting graph reads.

### Version

- [Branch](branch.md) — Give an experiment a separate head at the same starting point.
- [Diff](diff.md) — Compare the same use in two graph revisions.
- [Merge](merge.md) — Combine independent changes made from the same parent.
- [Restore](restore.md) — Return a session to the initial graph and preserve both later edits.

### Execute

- [Evaluate](evaluate.md) — Compute a value using the ordered inputs selected by the consumer.
- [Demand](demand.md) — Ask for a pending value and let the engine resolve its prerequisites.
- [Schedule](schedule.md) — Arrange work so an input is available before its reader runs.

### Optimise

- [Cache](cache.md) — Recognise a previous computation under the same execution contract.
- [Invalidate](invalidate.md) — Mark work affected by a change before requesting it.
- [Recompute](recompute.md) — Re-evaluate the reader of a changed line.

### Evolve

- [Observe](observe.md) — Introduce a new input at the next tick.
- [Propose](propose.md) — Distinguish choosing a declared reserve from proposing a new edge.
- [Apply](apply.md) — Publish an explicit graph edit for subsequent reads.
- [Replay](replay.md) — Correct a past observation and follow the consequences forward.
- [Learn](learn.md) — Let an operation add a connection that nobody typed in.

### Wait

- [Wait](wait.md) — Keep an operation open until what it needs arrives.
- [Wake](wake.md) — Complete everything that waited for one arrival.
- [Withdraw](withdraw.md) — Let an observation stop counting without erasing it.

### Substitute

- [Select](select.md) — Define which occurrences a candidate may replace.
- [Replace](replace.md) — Try an alternative formula in a candidate revision.
- [Qualify](qualify.md) — Check both formulas under the consumer’s acceptance rule.
- [Rollback](rollback.md) — Restore a prior choice only if the expected head still matches.

### Inspect

- [Audit](audit.md) — Tell a reader that needs an answer from one that needs the reason for it.
- [Trace](trace.md) — Read the operations that ran, grouped by tick and node ID.
- [Explain](explain.md) — Identify why the standby line becomes active.
- [Profile](profile.md) — Measure the work across every affected tick.
- [Compare](compare.md) — Test whether returning to an old graph changed its published history.

[Try the spreadsheet, build and supply examples](../cookbook.md).
