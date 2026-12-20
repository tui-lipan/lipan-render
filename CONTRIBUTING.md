# Contributing to lipan-render

Use Rust 1.96 or later. Keep the grid safe Rust. Leave widgets, PTY I/O,
input, display policy and platform handling with the host. A regression
test should show what a host observes, ideally against a fresh paint.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo test --locked --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --locked --all-features --no-deps
cargo check --locked --target wasm32-unknown-unknown --all-features --lib
```

See [qualification](qualification/) for longer randomized checks. For
performance work include the comparison revision, inputs, host, timing
boundary and rejected variants. Verify output in both directions.

Use Conventional Commits and sign each commit with `git commit -s` under
the [Developer Certificate of Origin](https://developercertificate.org/).
Changes are licensed under MPL-2.0. Explain breaking changes and how to migrate.

## Release

Update the manifest and lockfiles and run the checks above. Review
`cargo package --list` and `cargo publish --locked --dry-run`. After CI
passes, publish from the clean release commit with `cargo publish --locked`
and push the matching vX.Y.Z tag. The release job compares the published
archive's Git revision with the tag before creating a GitHub release.
Alternatively a maintainer may enable tag publishing with a scoped
`CARGO_REGISTRY_TOKEN` in the protected crates-io environment.
