# One read-only plan

The optional `query` feature exposes `Query::inspect` over a pinned snapshot. A host may construct that plan directly. A bounded text frontend lowers to the same plan. This is a small Cypher-style subset. No ISO GQL, full Cypher, LQL integration, writes, inference, or model-family dispatch is claimed.

```cypher
MATCH (d:Device {id:1})-[:LINK*1..3]->(v) WHERE v.id = 2 RETURN v.id
MATCH (v {id:2})<-[:LINK]-(u) RETURN count(u)
```

Exactly two distinct named variables, optional labels and numeric id predicates, one typed directed relationship, optional explicit inclusive depth range from 1 to 16, optional right-end ID equality, then the right variable, its id, or count of that variable. Keywords and count ignore case. Identifiers are case sensitive ASCII. Integers are unsigned decimal without leading zeroes. Inputs are capped at 4,096 ASCII bytes. Other clauses and duplicate predicates refuse. See [parser tests](../../crates/qlm-graph/src/cypher.rs).

An exact source ID uses binary lookup. Otherwise enumerate in logical ID order. Follow outgoing slots or the verified inverse in depth-first order. Within one path the same edge occurrence may be used only once. A second parallel edge remains eligible. Only the right endpoint is filtered. Visits charge each start probe and inspected slot including rejected slots. A caller must budget lookup comparisons, storage validation and result bytes separately. Depth bounds scratch. A visit limit bounds returned multiplicity. Failure discards the partial projection.

An inspection count is never evidence for an Engine commitment. Execution walks have different path semantics, including repeats. Keep those decisions with the caller. A future LQL adapter may reuse this plan for matching structural semantics. It must refuse inexpressible clauses.
