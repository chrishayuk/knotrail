# Knotrail file formats

**The layouts on this page are those of ordered1, the format of version 0.8 and before.** The engine no longer reads or writes these bytes. Only [`knotrail-convert`](cli.md#files-of-earlier-versions) reads them, and it turns them into repositories. The bytes of a repository are in [their own specification](ordered2-format.md).

| File | Contents | How to read it |
|---|---|---|
| `.db` | A repository, with its packs beside it | The [command line](cli.md) or Rust `Repository` |
| `.html` | Self-contained read-only graph projection with executable viewer code | Open a trusted export in a browser. Retain the repository for restoration |
| `.ktr` | One immutable ordered1 snapshot, of version 0.8 and before | `knotrail-convert` |
| `.db` | Private SQLite journal of complete ordered1 snapshots, of version 0.8 and before | `knotrail-convert` |

Extensions are conventions. Check the contents and the expected commit or root. The CLI emits JSON on stdout. A page in HTML cannot be read back as a graph.

## Snapshot layout

This defines the bytes that knotrail 0.8.0 accepts. That is the version with which `knotrail-convert` reads them. The format holds integer-valued nodes with one label, weighted typed edges, ports, immutable ordinal uses and provenance identifiers. A reader refuses unrecognised profiles. The format cannot encode arbitrary acquired programs, live continuations, numerical tiles or edits on its own.

The QLMCSR01 envelope keeps its name from the original graph experiments. All numbers are little endian. The externally selected root is SHA-256 over exactly the complete byte string. A hash calculated from incoming data alone is a content ID and supplies no assurance about its origin. Pair graph references with this root. A node ID is stable across revisions only under a publisher's explicit correspondence. Slot edits require repinning.

| Start | Bytes | Contents |
|---|---:|---|
| 0 | 8 | ASCII QLMCSR01 |
| 8 | 16 | Four u32 counts N nodes, E uses, profile and parent length 40, body length 48 × (N+E) |
| 24 | 8 | ASCII ordered1 |
| 32 | 32 | Parent root, all zero at genesis |
| 64 | 8N | Strictly increasing positive u64 identifiers |
| 64 + 8N | 12(N+1) | Three arrays of N+1 u32 offsets, body bytes then forward pairs then inverse pairs |
| 76 + 20N | 8E | Forward pairs of zero-based target row and output port, both u32 |
| 76 + 20N + 8E | 8E | Inverse pairs of owner row and zero-based slot, both u32 |
| 76 + 20N + 16E | 48(N+E) | Each node record immediately followed by its outgoing relationship records |

The first 24 bytes describe the envelope. The 40-byte extension ends at byte 64. Compute the exact file size as `76 + 68*N + 64*E` using checked arithmetic. The three offset arrays contain relative byte offsets in the record area, forward pair indices and inverse pair indices respectively. All ranges are half-open.

For owner row `i` and slot `s`, read forward pair `forward_offsets[i] + s`. Resolve its target row through the ID array. The matching relationship record starts at `record_base + body_offsets[i] + 48*(1+s)`. The node occupies the first slot at `record_base + body_offsets[i]`. Never sort the outgoing slots. For example, the [grid fixture](../workbench/Fixtures/grid.ktr) begins its record area at byte 572. Row 0 has target rows 3, 3 and 4 with ports 0, 1 and 2. Its first two uses resolve to distinct connections to node 4.

Every record begins with a 32-byte identifier field. Use one to 32 bytes matching ASCII `[A-Za-z_][A-Za-z_0-9]*` followed by zero padding. A positive u64 source record ID comes next. The last eight bytes are a two's complement signed i64 on the node and a finite IEEE binary64 weight on each relationship. Preserve signed zero. The identifier denotes a domain label or relationship role respectively. Evidence records live in the publisher's provenance scope. This profile preserves their IDs and does not verify external evidence content.

Check the byte cap before hashing. Require exact total length, a body length representable by u32 and an addressable slice. Offset arrays start at zero, are monotone and terminate at their section counts. Each body extent contains one node plus exactly its degree in relationships. Require each target in range. For each destination, verify every inverse pair points back to it, belongs to an existing outgoing slot and strictly increases lexicographically. Equal total counts then establish full coverage. Validate every record before returning a borrow. A physical or logical change requires a fresh root. Other semantics require a different profile and explicit negotiation. There are no optional trailing fields.

## Journal layout

The journal of knotrail 0.8.0 keeps this table in a dedicated database.

```sql
CREATE TABLE IF NOT EXISTS qgraph_v1(
  revision INTEGER PRIMARY KEY,
  root BLOB NOT NULL UNIQUE CHECK(length(root)=32),
  data BLOB NOT NULL
) STRICT;
```

Each row stores the raw 32-byte SHA-256 digest of `data` and the complete snapshot bytes. The highest revision is the head. The parent digest lives inside the snapshot. The first parent is zero. An empty table also reports zero as its head. A stored zero root is invalid. A point read checks one row. An audit checks the chain back to genesis.

## Compatibility

These bytes no longer change. `knotrail-convert` turns each revision into a commit and keeps the old root in a note beside it. Keep the old files and their trusted roots until nothing needs them. Nothing converts QLM checkpoints or arbitrary SQLite schemas.
