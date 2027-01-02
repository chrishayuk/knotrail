# Publishing the crates

Publishing is permanent. A version can be yanked but never replaced. Publish only from a clean, tagged commit on `main` with passing CI.

1. Set the version in both manifests and in `bindings/python/knotrail/_version.py`. Update the CLI's exact dependency on the library, both `Cargo.lock` files, the [changelog](../CHANGELOG.md) and the versions in the README and [getting started](getting-started.md). The registry keeps the README as uploaded, so it must already be right.
2. Run `scripts/check.sh`, then `cargo +1.88.0 check --locked --workspace --all-features` for the declared minimum Rust version. The script leaves out the [simulated loss of power](#the-simulated-loss-of-power), which 1.0 needs.
3. Inspect `cargo package --list -p knotrail` and `cargo package --list -p knotrail-cli`.
4. Run `cargo publish --locked --workspace --dry-run`. This builds both packages as the registry would.
5. Merge, then tag the merge commit.
6. Run `cargo publish --locked --workspace` from the tag. Cargo uploads the library before the CLI that depends on it.
7. In an empty directory, check `cargo install --locked knotrail-cli` and `cargo add knotrail`.
8. On a Mac, run `workbench/package.sh` from the tag. Open the unpacked app once, upload the archive to the release with `gh release upload` and add its SHA-256 and the steps for the first launch to the release notes.
9. **Knotrail Learn**, once the library is on crates.io. Learn has its own lock file and is released apart, so it depends on the published library. Require the new minor version with a caret, for example `knotrail = "0.12"`, not an exact pin, and update `crates/knotrail-learn/Cargo.lock`, the exact pins of `experiments/learn` and the requirement that `scripts/check-learn.sh` expects. Run that script. If Learn's public API names types of the library, moving to a new minor version of the library is a new minor version of Learn. Run `cargo publish --locked --manifest-path crates/knotrail-learn/Cargo.toml --dry-run`, then publish it, and check `cargo add knotrail-learn` in an empty directory.
10. Ask consumers that pin a Git revision to move to the published version.

**The converter ties the engine to the SQLite of 0.8.0.** `knotrail-convert` links this engine and knotrail 0.8.0, the version that wrote the files it reads, and both with one SQLite. So as long as the converter is built, the `rusqlite` of the engine must stay compatible with that of knotrail 0.8.0. If the engine needs another one, a v0.8.x with it has to be released first, or the converter stays behind at a tag.

## The simulated loss of power

**The full [simulation](ordered2.md#a-simulated-loss-of-power) is a condition of version 1.0.** The owner decided on 28 December 2026 to leave it out of v0.9. It last ran at commit `07f92fc`, where the two tests of saved sessions passed over 41,686 states.

For 1.0 it runs on a Mac with Apple silicon and on Linux, and the commit and the result are noted in the pull request of the release:

```sh
cargo test --release --locked --all-features --test power_loss -- --ignored --skip the_same_with_many_more_states
```

**A killed process and a loss of power are two things.** What a killed process has written stays with the operating system, and the tests of v0.9 cover that. After a loss of power only what reached the device is left. Release notes name the two apart.
