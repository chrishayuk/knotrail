# Publishing the crates

Publishing is permanent. A version can be yanked but never replaced. Publish only from a clean, tagged commit on `main` with passing CI.

1. Set the version in both manifests. Update the CLI's exact dependency on the library, both `Cargo.lock` files, the [changelog](../CHANGELOG.md) and the versions in the README and [getting started](getting-started.md). The registry keeps the README as uploaded, so it must already be right.
2. Run `scripts/check.sh`, then `cargo +1.88.0 check --locked --workspace --all-features` for the declared minimum Rust version. Then run the [simulated loss of power](ordered2.md#a-simulated-loss-of-power), which the script leaves out because it takes long, on a Mac with Apple silicon and on Linux: `cargo test --release --locked --all-features --test power_loss -- --ignored --skip the_same_with_many_more_states`. Note the commit and the result in the pull request of the release.
3. Inspect `cargo package --list -p knotrail` and `cargo package --list -p knotrail-cli`.
4. Run `cargo publish --locked --workspace --dry-run`. This builds both packages as the registry would.
5. Merge, then tag the merge commit.
6. Run `cargo publish --locked --workspace` from the tag. Cargo uploads the library before the CLI that depends on it.
7. In an empty directory, check `cargo install --locked knotrail-cli` and `cargo add knotrail`.
8. On a Mac, run `workbench/package.sh` from the tag. Open the unpacked app once, upload the archive to the release with `gh release upload` and add its SHA-256 and the steps for the first launch to the release notes.
9. Ask consumers that pin a Git revision to move to the published version.

**The converter ties the engine to the SQLite of 0.8.0.** `knotrail-convert` links this engine and knotrail 0.8.0, the version that wrote the files it reads, and both with one SQLite. So as long as the converter is built, the `rusqlite` of the engine must stay compatible with that of knotrail 0.8.0. If the engine needs another one, a v0.8.x with it has to be released first, or the converter stays behind at a tag.
