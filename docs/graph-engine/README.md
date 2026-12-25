# Graph engine

**Review draft 0.1** · The Rust package lives inside QLM. It has no upward dependency on its first consumer. No new released checkpoint version or public stability guarantee is implied.

```text
working graph → scoring and eligibility → qlm_graph::visit ← standalone circuit
                                              ↓
                            ordered direct and second-hop witnesses
                                              ↓
                              caller validation and reduction
```

A scoped occurrence is an instance under a selected immutable authority. A typed value includes its interpretation and domain. A directed use binds one source slot and role to a target, retaining the output position where the profile provides one. Equal payloads, computations and outputs do not permit exchanging occurrences. A producer can supply a reference before reading its value. The model graph declares what may execute. Session observations, live demands, effects and remaining budgets have their own identity.

## Normative ordered expansion

A caller MUST select one immutable view, validate the start and make each scored row total before returning it. Missing mandatory information MUST refuse or remain pending under the calling contract. Providers MUST preserve the ordered multiplicity of starts and hops. Each first hop is observed before requesting the second row. Expand a second row for every first arrival when enabled. Multiply factor by first weight and then second weight in binary64. An error stops future visits and callers MUST discard partial output. Validation of scores, exclusion, arithmetic policy, bounded support and final reduction belong to the consumer. See the [worked integration](../architecture/walk-rows.md).

## Independent checks

Use `cargo tree -p qlm-graph`, `cargo test -p qlm-graph`, `cargo run -p qlm-graph --example circuit` and `cargo test -p qlm-wgraph`. Copy only the graph crate into an empty directory to repeat its tests outside this workspace. The examples and tests carry no model data. The package is unpublished.

## Adoption ledger

| Capability | Before | Candidate | Retirement gate |
|---|---|---|---|
| Walk ordering | Private nested expansion in qlm-wgraph | One public implementation in qlm-graph, called by ordinary and prepared visits | Delete private loop, prove order, failure and replay parity, independent review and CI |
| Row lifetime | Temporary shared allocation even on ordinary reads | Compact owned ordinary rows, shared prepared rows | No reduction in measured peak claimed. Keep DB-75 open |
| State, selection, revisions | Engine graph and session | Unchanged | No identity debt closed |
| Checkpoint storage | qlm-format and Engine admission | Unchanged | Require independent round trip, interventions and future continuation before replacement |

No retirement credit for a move. The reusable primitive is the fallible ordered expansion including its first-error boundary. There is still one expansion implementation in the candidate. No general execution scheduler, private session, alternate scorer or cache is introduced.
