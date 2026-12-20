# Renderer qualification

Run these deterministic checks from the repository root with Rust 1.96 or
later. The separate Cargo workspace builds the local renderer with graphics
support and pins the development references in [Cargo.lock](Cargo.lock).
It needs no display, PTY or terminal queries.

```sh
cd qualification
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
```

The [three tests](tests/differential.rs) exercise 443,000 cases.

| Test | Cases | Reference |
| --- | ---: | --- |
| `clipped_text_matches_grapheme_writes` | 250,000 writes | Compare the returned column and cells against individual graphemes placed with `Buffer::put`. Include controls, combining marks, emoji, CJK, Hangul and clipping on either side. |
| `moving_recycled_rows_match_fresh_paints` | 68,000 frames | Move a pair of buffers and paint four rows at each of 17 widths. Compare the recycled paint with a fresh grid using individual ASCII cells and ordinary string writes for mixed CJK labels. Exercise overlays, links, wide glyphs, copies and scrolling before recycling. |
| `incremental_ansi_matches_fresh_output` | 125,000 frames | Feed ANSI deltas in fragments of 1–23 bytes to lipan-vt. Compare each visible cell with a full repaint into a reset terminal, including combining marks, attributes, colors and underline color. |

Both frame tests check logical damage against a column scan that includes
the complete old and new glyphs at each edit. The ANSI comparison checks
agreement between two rendering paths under the same terminal emulator.
It does not measure display latency or establish compatibility with every
physical terminal. The text reference shares the renderer's Unicode data.

To reproduce a failure, keep the same source revision and lockfile, then
run the failing test from this directory. For example, use
`cargo test --locked --test differential incremental_ansi_matches_fresh_output -- --exact`.
The tests use xorshift32 seeds 93,817,654 for text, 779,111 for moving grids
and 1–50 for ANSI. Each sequence carries state between steps, so replay
from the start of the sequence when reducing a failure.
