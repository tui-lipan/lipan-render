# Renderer regression checks

Run commands from the repository root. Add a focused regression for the behavior a
caller observes, then use the separate differential suite to check the broader change.

## Focused checks

- [Recycled grids](../../tests/recycled.rs) — `cargo test --locked --test recycled`
  compares rotated buffers with fresh paints. Include a nonzero origin and check
  damage across the full width of both old and new glyphs.
- For [label fast paths](../../src/frame.rs), use the same suite. Compare accepted
  ASCII/CJK labels with ordinary text writes. Check that a rejected label leaves
  the row available for fallback. Finish deferred fills with `Frame::buffer_mut`.
- [ANSI output](../../tests/ansi.rs) — `cargo test --locked --test ansi` exercises
  fragmented output in `lipan-vt` and control filtering. For underline changes,
  cover both the default presenter and `Changes::<false>`.
- [Partial repaints](../../examples/replay.rs) — `cargo test --locked --example replay`
  exercises split input and a fixed PTY child on Unix or Windows. Check that
  replay repaints the union of rows changed across both buffer generations.

## Differential qualification

`cargo test --locked --manifest-path qualification/Cargo.toml --all-features`
runs [the differential tests](../../qualification/tests/differential.rs) with
`graphics` enabled. Keep the references independent of the optimization under
test. For instance, the damage reference scans columns without cached row metadata.
Use the [qualification guide](../../qualification/README.md) to reproduce a failing sequence.

## Full CI coverage

Use the [root checks](../../CONTRIBUTING.md) for formatting, Clippy, tests, rustdoc
and WebAssembly. [CI](../../.github/workflows/ci.yml) also checks renderer independence,
runs `cargo package --locked` on a clean checkout, and runs formatting and Clippy
separately in `qualification/`. The test matrix covers Linux, macOS and Windows.
