# Contributing

Run `scripts/check.sh` with stable Rust, Python 3 and a C compiler. Keep the default library dependency-free and domain-neutral. Add features at a real consumer boundary. Keep UI presentation separate from the Rust query and execution semantics.

For a traversal change, supply an independent expected order and an adversarial case such as duplicate uses, cancellation or a one-short budget. For storage, include malformed input with a recomputed digest, a valid historical read and a failed publication. After a change to what is written or synced, run the [simulated loss of power](docs/ordered2.md#a-simulated-loss-of-power) by hand. All of it is a [condition of 1.0](docs/releasing.md#the-simulated-loss-of-power). Document additions to the [contract](docs/README.md), resource costs and compatibility limits. Examples must run in CI.

The history was written again on 29 December 2026. If your clone or branch is older, read [old and new commit ids](COMMITS.md) before you merge or push.

## Until version 1.0: one way for each thing

Breaking changes are welcome when they make the architecture simpler, remove a second way of doing something or make a guarantee stronger. There is one storage format, one way to execute, one life cycle of a session and one supported way to express each capability.

- When a replacement becomes the authority, the old implementation goes, and so do its uses in consumers. A migration that adds the new one and keeps the old one without an end is not finished.
- No compatibility layers, fallbacks while running, second engines or parallel storage only to keep old behaviour.
- Old implementations stay available as tagged releases. Converting data belongs in a tool of its own, such as `knotrail-convert`.
- A faster way to execute is welcome as an optimisation of the same computation, checked against it. It is not a second meaning.

Every pull request that replaces something says what is now the authority, what was deleted, which behaviour stayed and which changed on purpose, and what independent evidence shows it. If the old implementation cannot go yet, it names what is in the way and the release that removes it.

## Derived data never changes an answer

No missing, damaged or inconsistent derived data may silently change the result of a computation. This includes the data that says whether other data is valid. Such a mark must be one that can be checked by itself, or be made again from the evidence, or count as doubt when neither is possible. Doubt costs work or ends in a refusal by name.

A change that stores a new mark of this kind says which of the three it is, and comes with a test that damages it.

## Recovery never makes it worse

Recovery never makes the original state worse, and no maintenance operation may turn a repository that can be recovered into one that cannot. This holds for every version. In this order:

1. **Preserve the evidence.** The damaged original stays as it is, and what is recovered goes somewhere else, unless it is shown that nothing else can be lost.
2. **Never return a wrong result in silence.**
3. **Recover by itself only where that is shown to be safe.**
4. **Otherwise refuse clearly,** by a name that says what is damaged.
5. **Document the procedure** that somebody follows then.

**Recovery must never introduce incorrect knowledge into an unaffected session, including through shared computational results.** So recovery is tested with healthy sessions and evolutions in the same repository, which go on learning afterwards.

A damage test does not stop at the first answer. It goes on working until maintenance has run by itself, such as the joining of segments, the dropping of results over the limit and the emptying of SQLite's log. Damage that costs nothing at first can spread there.

## Evidence

Describe the previous implementation, what can be removed, the conformance gate and remaining gaps. Never claim equivalence from final values alone. Do not include private model data, credentials, local captures or build products.
