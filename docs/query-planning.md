# One read-only plan

The optional `query` feature runs a plan on one version of a graph: `Query::run` on an [ordered2](ordered2.md) graph, which is experimental, and `Query::inspect` on an ordered1 snapshot. A host may construct that plan directly. A bounded text frontend lowers to the same plan. This is a small Cypher-style subset. No ISO GQL, full Cypher, LQL integration, writes, inference, or model-family dispatch is claimed.

```cypher
MATCH (d:Device {id:1})-[:LINK*1..3]->(v) WHERE v.id = 2 RETURN v.id
MATCH (v {id:2})<-[:LINK]-(u) RETURN count(u)
```

Exactly two distinct named variables, optional labels and numeric id predicates, one typed directed relationship, optional explicit inclusive depth range from 1 to 16, optional right-end ID equality, then the right variable, its id, or count of that variable. Keywords and count ignore case. Identifiers are case sensitive ASCII. Integers are unsigned decimal without leading zeroes. Inputs are capped at 4,096 ASCII bytes. Other clauses and duplicate predicates refuse. See [parser tests](../src/cypher.rs).

An exact source ID uses binary lookup. Otherwise enumerate in logical ID order. Follow outgoing slots or the verified inverse in depth-first order. Within one path the same edge occurrence may be used only once. A second parallel edge remains eligible. Only the right endpoint is filtered. Visits charge each start probe and inspected slot including rejected slots. A caller must budget lookup comparisons, storage validation and result bytes separately. Depth bounds scratch. A visit limit bounds returned multiplicity. Failure discards the partial projection.

## The two formats

Both give the same results in the same order for the same number of visits, and refuse with one visit less. [Random graphs](../tests/query_graph.rs) show this, before and after edits. What differs:

| | ordered2, `run` | ordered1, `inspect` |
|---|---|---|
| The answer | `Answer` with the commit, and the number of uses read | `Report` with the root |
| `RETURN v` | Occurrences with all their properties | Nodes with their one value |
| Damage | Found when a chunk is read, and then the whole answer is refused | Found when the snapshot is opened |
| Backwards | Also reads the row of each owner, because only that has the slots. These are reads and no visits | The slots are in the inverse |

So a budget of visits bounds the work forwards. Backwards it does not: one visit can read a row of any length. So `run` takes a second limit, on the uses that it reads. Over it the query is refused as `Unanswered::Reads` with the number that was read, and the use over the limit is not read. `Answer::reads` says how many an answer took. Rows of more than 16 uses are read once in a query and kept until it ends, with 24 bytes for each use. So there are at most 16 reads for each visit, and once all uses in longer rows, and the second limit bounds what is kept too. See [what a query costs](performance.md#a-pattern-query-on-both-formats).

## Not for execution

An inspection count is never evidence for an Engine commitment. Execution walks have different path semantics, including repeats. Keep those decisions with the caller. A future LQL adapter may reuse this plan for matching structural semantics. It must refuse inexpressible clauses.
