# Changelog

## Unreleased

- Hash each published snapshot once and use CPU SHA-256 instructions where available. Revisions of 100,000 nodes publish about 2.4 times faster. The ordered1 bytes and journals are unchanged.
- Add `Snapshot::identify` to compute a root and validate structure in one pass.

## [v0.1.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.1.0) — 2026-12-25

First public engineering preview.

- Traverse ordered resident rows with a dependency-free Rust library and a fallible observer.
- Encode and validate immutable ordered1 snapshots with provenance and forward and inverse indexes.
- Publish full snapshots to a private SQLite journal, audit history and restore a pinned revision.
- Inspect bounded Cypher-style patterns and export a portable HTML view with the CLI.
- Build a native macOS 14+ Workbench with a statically linked Rust engine.

The API and storage profile are experimental. The journal supports linear history. Workbench edits stay in memory until saved to new snapshots. See [compatibility](docs/conformance.md) and the [roadmap](roadmap.md).
