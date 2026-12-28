# How a cause is built

**This is version 2 of the rules,** used since v0.9.

[Draft specification](specification.md) · [Computation](compute.md) · [Byte specification of ordered2](ordered2-format.md)

The **cause** of a result is a SHA-256 digest of everything that the result depends on. Two results with the same cause are the same result, so the engine runs an operation again only when its cause is new. A saved session finds its results by their cause. This page gives every byte, so that the promise that causes stay the same can be checked.

A small graph that meets every rule here is in [the fixture](../tests/data/causes.json), and [once more](../tests/data/causes-undeclared.json) without numerical rules. [One test](../tests/causes.rs) compares it with the engine. A [reader in Python](../scripts/check-causes.py) computes it from this page alone, without the Rust code.

## Fields

The digest is taken over a sequence of fields. Each field is one byte for its tag, eight bytes for the length of its content, and the content. All integers are unsigned and little endian. Nothing comes before the first field or after the last one.

| Tag | Name | Content |
|---:|---|---|
| 0 | Operation | Used three times, see below |
| 1 | Use | One stored use |
| 2 | Caused | The provenance of what is read, 32 bytes |
| 3 | Identified | The identity of the value that is read, 32 bytes |
| 4 | Before the start | Empty |
| 5 | Observed | The identity of the observed value, 32 bytes |
| 6 | Replaced | The identity of the value put in place of the result, 32 bytes |
| 7 | Blocked | Empty |
| 8 | Pending | Empty |
| 9 | Watched | The pin of a topic, 32 bytes |
| 10 | Found | Used twice for each occurrence found, see below |
| 11 | | Never part of a cause |
| 12 | Method | The pin that `Methods::of` returns, 32 bytes |
| 13 | Version | The text `knotrail.cause.2`, 16 bytes |
| 14 | Numerics | The pin that `numerics` returns, 32 bytes |

An **identity** is the pin that the consumer's `Operations::identity` returns for a value. The engine does not say how it is made.

## Order

1. Tag 13. Every cause and every provenance begins with it.
2. Tag 0 with the 32 bytes of `Operations::version`.
3. Tag 14, only if the consumer declares numerical rules.
4. Tag 0 with the id of the occurrence, 8 bytes.
5. Tag 0 with the declaration of the occurrence, in the bytes of [ordered2](ordered2-format.md#declarations): origin, label, and the properties in ascending order of their names.
6. Tag 12, only if the operation names a method.
7. If the result is replaced, tag 6. **Then the digest ends here.**
8. For each use, in the order of its slots, two fields: tag 1 with the stored use, and then one field for [what it reads](#what-a-use-reads).
9. Tag 5, only if a value was observed for this occurrence at this tick and was not withdrawn.
10. For each topic that the operation watches, in ascending order of the 32 bytes of its pin: tag 9 with that pin. Then, for each occurrence found there in ascending order of ids: tag 10 with its id, 8 bytes, and tag 10 with its declaration.

The content of tag 1 is what ordered2 stores for a use:

| Bytes | Content |
|---:|---|
| 8 | Id of the use |
| 8 | Id of the target |
| 8 | Weight, binary64. The sign of a zero counts |
| 4 | Port |
| Rest | Declaration of the use, with its role in the place of the label |

The pin of a topic is the SHA-256 digest of the length of its kind in 8 bytes, the kind, and the key.

## What a use reads

A use with a delay of `d` reads its target at the tick `d` before this one. The first rule that fits decides:

| When | Field |
|---|---|
| The use is a candidate and was not selected | 7 |
| That tick is before the first, or the target was not in the graph of that tick | 4 |
| The use depends on the history of its target | 2, with the **provenance** of the target at that tick. It has one also while it is pending |
| The use depends on the value alone, and there is one | 3 |
| The use depends on the value alone, and the target is pending | 8 |

While a use that is not a candidate reads something pending, and the operation does not accept that, `select` is not asked. Then no candidate counts as selected.

## Provenance

The provenance of a result is a digest by the same rules, with one difference. A use that depends on the value alone gives tag 2 with the provenance of its target, where the cause has tag 3 or 8. So the two are equal if no use of the occurrence depends on a value alone.

A pending result has a cause and a provenance by the same rules.

## What follows from this

- Two occurrences with the same declaration and the same inputs have different causes, because their ids differ. The ids of uses count in the same way.
- The slot of a use is not written, but the order of the uses is. Moving a use changes the cause.
- The delay, the dependence, and whether a use is a candidate are not written. They come from the consumer's code, so `version` has to cover them. The same holds for what an operation waits for.
- The tick is not written. A result can be the same one as at an earlier tick.
- **The first field says by which version of these rules a cause was made.** Up to v0.8 there was no such field, and none for numerical rules. So no cause of v0.8 is one of today, and results saved by v0.8 are not found. They are computed again. The fixture of v0.8 is in [its release](https://github.com/chrishayuk/knotrail/blob/v0.8.0/tests/data/causes.json).
- Numerical rules are written although `version` could cover them. A consumer can then name them apart, and a result is still never used again under other rules, also in a file that several sessions share. Declaring rules for the first time changes every cause once.
