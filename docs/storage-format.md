# Experimental ordered1 profile

**Opt-in review draft.** This defines the bytes accepted by the reference implementation. No change to QLM checkpoint version 3. The codec supports integer-valued nodes with one label, weighted typed edges, ports, immutable ordinal uses and provenance identifiers. It refuses unrecognised profiles. It cannot encode arbitrary acquired programs, live continuations, numerical tiles or edits on its own.

Knotrail retains the experimental QLMCSR01 envelope. All numbers are little endian. The externally selected root is SHA-256 over exactly the complete byte string. A hash calculated from incoming data alone is a content ID and supplies no assurance about its origin. Pair graph references with this root. A node ID is stable across revisions only under a publisher's explicit correspondence. Slot edits require repinning.

| Start | Bytes | Contents |
|---|---:|---|
| 0 | 8 | ASCII QLMCSR01 |
| 8 | 16 | Four u32 counts N nodes, E uses, header length 40, body length 48 × (N+E) |
| 24 | 8 | ASCII ordered1 |
| 32 | 32 | Parent root, all zero at genesis |
| 64 | 8N | Strictly increasing positive u64 identifiers |
| 64 + 8N | 12(N+1) | Three arrays of N+1 u32 offsets, body bytes then forward pairs then inverse pairs |
| 76 + 20N | 8E | Forward pairs of zero-based target row and output port, both u32 |
| 76 + 20N + 8E | 8E | Inverse pairs of owner row and zero-based slot, both u32 |
| 76 + 20N + 16E | 48(N+E) | Each node record immediately followed by its outgoing relationship records |

Every record begins with a 32-byte identifier field. Use one to 32 bytes matching ASCII `[A-Za-z_][A-Za-z_0-9]*` followed by zero padding. A positive u64 source record ID comes next. The last eight bytes are a two's complement signed i64 on the node and a finite IEEE binary64 weight on each relationship. Preserve signed zero. The identifier denotes a domain label or relationship role respectively. Evidence records live in the publisher's provenance scope. This profile preserves their IDs and does not verify external evidence content.

Check the byte cap before hashing. Require exact total length, a body length representable by u32 and an addressable slice. Offset arrays start at zero, are monotone and terminate at their section counts. Each body extent contains one node plus exactly its degree in relationships. Require each target in range. For each destination, verify every inverse pair points back to it, belongs to an existing outgoing slot and strictly increases lexicographically. Equal total counts then establish full coverage. Validate every record before returning a borrow. A physical or logical change requires a fresh root. Unsupported semantics require a different profile and explicit negotiation. There are no optional trailing fields.
