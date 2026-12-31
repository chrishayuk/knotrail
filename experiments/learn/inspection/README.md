# Graph authority audit on Learn 0.2.0-alpha.1

This experiment uses the public Core 0.10.2 and Learn preview APIs. It has no dependency on an arithmetic interpreter. All input graphs must be trusted local fixtures. The optional writer operates on a disposable copy only.

## What survives

The reader takes a file, immutable revision and subject node. It uses Core's verified store, Learn's reopen and Definition::at, lists all node labels and property names, and follows ordered outgoing uses from the subject with cycle detection. An edge tuple is [owner, slot, use ID, role, destination, output port]. The reader can inspect the relationships without evaluating the program. It cannot infer a dynamic invocation from a static edge.

On the original INVENT-005 single graph the reader found 17 reachable nodes, 20 directed uses, 49 example nodes and zero stored assessment records. The shared and fixed curricula contain scalar lessons and task numbers. The search index, competition among offers, promotion decisions, use history, held results and evidence group declarations cannot be reconstructed from those graphs. The research interpreter still supplies instruction semantics. All execution trials here run in fresh processes without in-memory search structures.

The experimental writer appends one Core revision with a subject edge to the original computation plus ordered case edges. The assessment carries the original pin, declared population, objective, protocol and budget. Cases preserve identity, expected outcome, observed outcome when present and interpreter work. The reader checks the direct parent, then recomputes the paired coverage and exact agreement using Learn qualify. A missing output stays missing. The study's writer trusts the producer of these case observations. It cannot establish their independence. No grants or acquisition origins are inferred. With no external declarations the alpha's independence result is Unknown.

The experiment admits one assessment revision per private copy. Stale parents, duplicate keys and empty populations are refused. Results from a temporary intervention are attached to the unchanged subject. A new assessment does not withdraw the executable. The unchanged execution response is checked independently after writing the revision. This layout demonstrates feasibility for these fixtures. It is not a general event schema, a migration tool or a change to the public library.

## Freeze review

| Surface | Decision and limits |
|---|---|
| Definition and permissions | Candidate for review. Definition::at establishes membership in the pinned graph. The consumer still identifies definition heads and enforces the two permission flags. |
| Acquisition lineage and independence | Candidate for review as a declaration checker. Origins, completeness, actual earlier parent revisions and label producers must be supplied. A dependency walk on the current graph loses historical information. |
| Conditional equivalence | Keep separate by contract. Equal work and answers diverged under denial and future search. These are research fixtures from one instruction grammar. |
| Qualification | Retain separate eligibility, invocation, response, work, continuation, and missing coverage. Native evidence attachment is experimental. Test independent producers and repeated revisions before freezing a schema. |
| Investigation index and computational credit | Continue performance and consumer qualification. The diagonal selector in INVENT-006 is specific to its grammar and does not qualify the alpha's general investigation index. |

## Reproduction

Build with Rust 1.88 using `cargo +1.88.0 build --release --offline --locked`. On a copy, run `learn-inspection FILE PIN ROOT` for inspection. The optional fourth argument `record` consumes a single JSON scope from stdin. The independent INVENT-006 futures.py adapter supplies actual executions and negative controls. Rebuild and replay instructions are in the companion research archive.
