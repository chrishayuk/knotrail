# Graph model and execution

**Embedded operation is a permanent requirement.** Applications must be able to open, validate, query, traverse and revise local graphs entirely in process and offline. Keep network, server, credential and deployment requirements out of the library. Any future service must be an optional consumer of the same public operations.

```mermaid
flowchart LR
    A[Application] -->|pin view| R[Resident rows]
    A -->|pin root| S[Immutable bytes]
    J[SQLite journal] -->|read one revision| S
    S --> V[Validate layout and inverse]
    R --> P[ScoredRow]
    V --> P
    P --> E[visit]
    E --> W[Ordered witnesses]
    W --> A
    V --> I[Bounded inspection]
```

## Three structural concepts

A **scoped occurrence** identifies one instance under a particular authority. A **typed value** has a domain and interpretation. A **directed use** connects a source slot to a destination and output port. A use has a role, an origin and a weight in the ordered1 profile. A snapshot node has a positive ID, a label, an integer value and an origin. The caller defines what the labels and origins mean.

In a graph publication identify a use by external scope, revision root, owner ID and original slot. Preserve that slot when a filter rejects earlier entries. A copied graph, a rebuilt index and a new body can have distinct validity scopes. An edit that moves slots requires an explicit correspondence before references can cross revisions.

## Embedding

For a sibling checkout add `knotrail = { path = "../knotrail" }` to a Rust application's dependencies. Enable the storage features only where needed. The [circuit](../examples/circuit.rs) supplies scored rows without allocating a graph object for each evaluation. The [grid](../examples/grid.rs) borrows rows from checked bytes with the same visitor.

The caller fixes a single view and passes three functions to [visit](../src/lib.rs). Fetch a total scored row, resolve a hop's destination and observe a contribution. A provider can hold references into immutable data. Any I/O that might fail must finish before returning a row. Visits hold at most an outer row and its current inner row. A provider cache has a separate lifetime and cost.

**Ordered expansion contract.** For each start, fetch its row once for that start. For each first hop, emit its direct contribution. If enabled, fetch the destination row and emit every second hop before advancing to the next first hop. Keep duplicates, self-uses and repeated starts. With first weight a, second weight b and factor f, calculate `(f * a) * b` in IEEE binary64. The observer sees the actual first hop and optional second hop. Observing a direct contribution precedes fetching its next row. Stop immediately on the first provider or observer error. The caller must discard staged results on error.

The application owns cancellation, start validation, score domain, overflow checks, admissibility, reduction, witness retention and budgets. Finite stored weights can still overflow a product. The inspection language uses edge uniqueness within a path. This policy must never leak into ordered expansion.

## Two ways to compute

| | Visitor | Incremental engine (experimental) |
|---|---|---|
| Entry point | `visit` | `compute::Session`, or `compute::Evolution` when operations edit the graph |
| Who drives | The application asks for each expansion | The engine finds and runs what a change affects |
| Storage | Any row provider | [ordered2](ordered2.md) commits |
| Keeps results | No | Yes, each named by its cause |
| Dependencies | One or two hops | The whole graph, with delays and choices made while running |

The visitor remains the supported interface. The [engine](compute.md) takes over the invalidation, history and session duties described below. The consumer still owns the operations and decides when equal values may be treated alike.

## Indexes, evidence and reuse

Physical positions are rebuildable. Binary search maps ascending logical IDs to row positions. A reverse entry points back to a specific owner and slot, allowing independent edits to parallel uses. Lookup costs logarithmic comparisons plus visited entries. Reverse membership is verified for the full graph before admission.

For reusable results retain the selected view, policies, inputs, ordered dependencies, origins and valid operations. Invalidate on any relevant change, including a newly eligible rival. The library supplies references and ordering. An application that promises resumability must also keep pending work, historical bindings, remaining budgets and any observations needed for legal future continuations. A root alone cannot reconstruct this session.
