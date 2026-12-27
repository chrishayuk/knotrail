# Compatibility and conformance

The package version identifies the Rust API. The byte profile uses the pair `QLMCSR01` and `ordered1` inherited from the original graph experiments. Keep both identifiers for compatible storage. An incompatible representation needs explicit negotiation. Reject unknown mandatory semantics before execution. Never infer application support from a successful structural check.

The deterministic grid snapshot contains 12 nodes and 16 uses. Its byte length is 1,916. The expected SHA-256 is `7a39d372347530a61260636f63fe9b30c648cd2ba425171c66274313d4657a77`. It is kept as [grid.ktr](../workbench/Fixtures/grid.ktr). A compatible reader must retain both slots from node 1 to node 4 and the third slot to node 5.

| Obligation | Executable control |
|---|---|
| Exact order, duplicates, early error, arithmetic order | [Exhaustive small wirings](../tests/order.rs) |
| Pinned bytes, truncated files, resealed invalid indexes, signed zero | [Storage controls](../tests/storage.rs) |
| Acknowledged publication, stale writes, interruption, damaged history | [Journal controls](../tests/storage.rs) |
| Uses in order of arrival, by relationship, through edits and undo | [Incoming controls](../tests/incident.rs) and the [arrivals example](../examples/arrivals.rs) |
| Outgoing uses by relationship, through edits and undo, reading only what a visit reports | [Outgoing controls](../tests/outgoing.rs) and the [round example](../examples/round.rs) |
| Both directions agree with two plain lists through changes, undoing and nested regions, and a refusal changes nothing | [Linked controls](../tests/linked.rs) |
| Attributes and the holders of a value agree with a full search through changes, undoing and nested regions, and an id never means another node | [Attribute and id controls](../tests/attributes.rs) |
| Experimental: a check names the operation at which a wrong declaration or an outside change shows, and finds nothing in the random histories above | [Check controls](../tests/check.rs) |
| Edits in place restore a graph and its indexes after stopping at every edit, at every limit and in a panic | [Undo controls](../tests/undo.rs) |
| A line is found exactly when trying every order finds one, and kept nodes take exactly what they reach | [Structure controls](../tests/structure.rs) |
| Experimental: in `compute`, what is found under a topic, or that nothing is, equals a cold run and a plain recursion, for edits, learned graphs, corrected pasts and refused calls | [Topic controls](../tests/topics.rs) and the [blockers example](../examples/blockers.rs) |
| Experimental: a probed session never differs from one that was not probed, also after refusals and panics, and its effects are those of a look at everything | [Probe controls](../tests/probe.rs) |
| Experimental: a result kept because its operation had not looked at what changed equals that of a cold run, with its cause and provenance | [Unread controls](../tests/unread.rs) |
| A walk in each order makes the same calls as a plain one, and none after the first error | [Walk controls](../tests/walk.rs) |
| Experimental: strictly in turn, a failure at any of 128 positions leaves nothing asked of a later operation, and both schedules give and charge the same | [First-error controls](../tests/first_error.rs) and the random histories in the [topic controls](../tests/topics.rs) |
| Postings keep every value in its place until it is released | [Posting controls](../tests/postings.rs) |
| Rows match a plain list and undo exactly, and a stamp is known exactly where its numbers kept their meaning | [Row and name controls](../tests/rows.rs) |
| Owners of a value, and a cycle check that agrees with a forward walk and can be stopped at every charge | [Structure controls](../tests/structure.rs) |
| Bounded paths, parallel slots, reverse traversal, retry | [Plan parity](../tests/query.rs) and [syntax](../src/cypher.rs) |
| Experimental: queries on ordered2 graphs give the results, order and visits of ordered1, refuse one visit short, and give no partial answer after damage | [Query controls](../tests/query_graph.rs) |
| A change as a commit, earlier commits, branches, verification, browser export | [Fresh CLI processes](../cli/tests/lifecycle.rs) |
| Experimental: ordered2 bytes stay the same, and a second reader gives the same verdict on forged histories | [Pinned history](../tests/pinned.rs) and the [byte specification](ordered2-format.md#a-second-reader) |
| Experimental: what an ordered2 graph reaches, the shortest way, the order and a cycle equal plain searches on random graphs, and one use fewer than needed is refused | [Analysis controls](../tests/analysis.rs) |
| Experimental: what the command line tool says about a repository is what the library says, and looking changes no byte beside it, also while another process writes | [Repository controls](../cli/tests/repository.rs) and [reading without a trace](../tests/ordered2_read_only.rs) |
| Experimental: every revision of an ordered1 history comes back from ordered2 commits | [Migration controls](../tests/migrate.rs) and the [converter](../convert/tests/convert.rs) |
| Experimental: ordered2 commits, branches, merges, damage | [ordered2 controls](../tests/ordered2.rs) and the [branching example](../examples/branches.rs) |
| Experimental: uses that depend on a value or on its history, in any mix, keep results and provenance equal to a cold run | Random histories in the [execution](../tests/compute.rs), [waiting](../tests/defer.rs) and [learning](../tests/evolution.rs) controls, and the [audit example](../examples/audit.rs) |
| Experimental: with early stopping, every result, cause and provenance equals a plain and a cold run after each of many changes, also in a new process. That includes a declaration that changes what its readers depend on, and new uses of history, which need no greater budget than in a plain session | [Qualification controls](../qualify/tests/schedule.rs), and by hand on [pretrained models](compute.md#on-a-real-model) |
| Experimental: a session saved step by step is byte for byte that of one save, outlives a killed process, and one that v0.7.7 saved continues | [Archive controls](../tests/archive.rs), [the saved file](../tests/saved_by.rs) and [what fits](../tests/archive_room.rs) |
| Experimental: imported programs keep order, repeats and names, run on the same engine and refuse what is unknown | [Import controls](../importers/vindex3/tests) and the [shared contract](../importers/contract/tests/model.rs) |
| Experimental: budgets and stops at every point, equal whatever is cached | [Budget controls](../tests/budget.rs) and the [budgets example](../examples/budgets.rs) |
| Experimental: waiting operations, what they wait for and what wakes them equal a cold run | [Deferral controls](../tests/defer.rs) and the [approvals example](../examples/approvals.rs) |
| Experimental: learned graphs, their results and commits equal cold ones | [Evolution controls](../tests/evolution.rs), [edit controls](../tests/evolution_edits.rs), [probe controls](../tests/evolution_probe.rs) and the [learning](../examples/learning.rs) and [supply chain](../examples/supply_chain.rs) examples |
| Experimental: waiting, withdrawal and learned connections across processes and concurrent commands | [Live CLI controls](../cli/tests/live.rs) and the [recorded shop](operations/shop.json) |
| Experimental: a replacement is accepted, rejected or left open as a plain evaluation says. Receipts of the first format keep their meaning, and damaged ones are refused | [Verdict controls](../tests/verdict.rs), [substitution controls](../tests/substitution.rs), [later edits](../tests/standing.rs), [tolerances](../tests/tolerance.rs) and the [substitute example](../examples/substitute.rs) |
| Experimental: warm results equal cold ones, choices, restarts, eviction | [Execution controls](../tests/compute.rs), [change controls](../tests/compute_changes.rs) and the [grid example](../examples/incremental.rs) |

Structures for an application's own graph are not marked here. [What you can count on](adopting.md#replace-your-own-graph-structures) says which are settled.

Run `scripts/check.sh` for the feature matrix, doctests, standalone examples, API docs, formatting, lint and embedded script checks and [offline documentation examples](../scripts/check-docs.py). The [format](storage-format.md) permits exact integer payloads and finite binary64 weights. Signed zeros must survive even though conventional floating equality treats them as equal. A structurally valid graph may still refer to an absent external resource or invalid domain operation. Validate those obligations independently.

The consumer must qualify migration relative to its supported future operations. Compare all declared results, ordered witnesses, pending dependencies, refusal and retry effects under the same limits. Test a targeted edit with unaffected siblings and a historical restore. An identical current result cannot establish that the next allowed edit is safe.
