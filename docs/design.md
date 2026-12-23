# Where the renderer ends

The original [renderer](https://github.com/tui-lipan/tui-lipan/tree/1ee3f1db80283028d7eadb2cf4cb286104a2d729/src/render)
painted inside the application framework. The independent crate owns the
operations a caller can use with a grid and a writer.

| Layer | Owns | Contract |
| --- | --- | --- |
| Application or framework | Widgets, layout, clipping decisions, effects, theme resolution | Supply a viewport and resolved paint. Bound dimensions before allocating. |
| lipan-render | Glyphs, coverage, colors, row storage, width repair, logical damage, output runs and ANSI | Borrow the current and previous grids. The host retains both. |
| Presenter | Terminal capabilities, graphics protocols, flushing, lost frames, cursor and generation acknowledgements | Advance the reference only after success. Clear uncovered areas after resizing. |
| Optional emulator and PTY | Program state and transport | Forward known glyph widths. A PTY recording needs neither a live terminal nor a widget tree. |

## Moving types across the boundary

The grid once imported a capture underline type, host links and a framework
color. Underline shapes and resolved terminal colors now live with cells.
The framework re-exports them through the same public paths. A hyperlink
uses a caller-supplied scope. The framework encodes a pane's generation
and index in that scope, preserving identity without depending on its arena.
Border junction policy stays with framework widgets.

The run scanner accepts a presenter. The standalone writer emits filtered
ANSI text. The framework supplies the terminal-specific color policy, Windows
console handling and protocol graphics. Both use the same changed-cell
iterator. Retained surfaces, overlay ownership, retries and synchronization
with the display remain framework responsibilities.

## Two comparisons per paint

1. A recycled row can supply glyphs when the cached bytes and resolved style
   match. The grid already stores the longest uniform ASCII run and tracks
   a separate prefix for padded labels. Direct cell mutation invalidates this
   evidence. Complete rows compare against text ink. Only the blank suffix
   needs to agree with the background.
2. Presentation compares the result with the last acknowledged grid. On
   eligible rows the renderer locates changed bytes before inspecting the
   edges. Mixed rows use logical cell comparisons. Damage expands to include
   complete old and new glyphs. The ANSI writer can omit logical differences
   its destination cannot show, such as a hyperlink target changing.

A host using partial paints must keep unchanged regions up to date. The
[replay example](../examples/replay.rs) combines damage since both buffer
generations. The [qualification suite](../qualification/) checks incremental
output against fresh paints and row damage against an independent scan.

## Measurements and validation

The [grid and application study](results/) includes measurements before
and after extraction, the cost of the first implementation and the effect
of changing the ASCII overwrite loop. The standalone benchmark paints
into one scratch grid. The framework's [row study](https://github.com/tui-lipan/tui-lipan/blob/main/docs/rendering/experiments/row-reuse.md)
also tests two rotating buffers. Repeating A/B can match recycled storage
even as every displayed character changes. Cycling three values and
increasing a counter separate replacement cost from reuse.

For the 0.1.0 integration we also built Rozi and Rozi Desktop at 2e163b7
against tui-lipan 359000a1, lipan-render 2a73398 and lipan-vt 0.2.0 on Linux.
In an isolated session we checked 1,024 ordered Unicode lines, a return
marker after leaving Neovim, and the session scrollback test. A desktop
capture under Sway with software rendering matched the pre-extraction
image byte for byte. This checks a specific interaction and image.
It does not measure GPU latency.

## Underline support

Standalone ANSI output preserves underline shapes. A host that emits a
single line for every underline can select `Changes::<false>::in_area`
and `Cell::same_output_for::<false>` starting with 0.1.1. This keeps
shape-only changes out of that host's output. Logical row damage still
includes the shape, so captures and graphical hosts retain the decoration.

## Mixed-width labels

A label can replace the next untouched row of a fresh frame if it begins
at the grid's left edge and fits in the supplied columns. Printable ASCII
and the renderer's two-column CJK letters have independent glyphs when
they form the entire line. Validate the whole string before committing
anything. A following combining mark, variation selector, tab or newline
can require different layout.

```rust
use lipan_render::{Buffer, Frame, Rect, Style};

let row = Rect::new(0, 0, 16, 1);
let mut grid = Buffer::empty(row);
let mut frame = Frame::fresh(&mut grid);
let text = "build 東京";
if !frame.try_write_label(row, text, Style::new()) {
    frame.buffer_for_rows(row).set_stringn(0, 0, text, 16, Style::new());
}
assert_eq!(frame.buffer_mut()[(6, 0)].width(), 2);
```

The example clips when the request is declined. Hosts can instead wrap
or insert an ellipsis. Use `write_ascii` for known ASCII and `put` for
a terminal glyph whose width the emulator already resolved.

Each tracked row stores at most one label. A 160-column ASCII/CJK label
holds up to 240 UTF-8 bytes, plus spare capacity and row metadata. Strings
reuse their allocations until row tracking is discarded. Raw edits
invalidate the affected label. The renderer checks the exact text, lead
style and any padding before reusing cells. ASCII/CJK labels with equal
byte lengths and column widths can reuse an unchanged prefix and suffix.
Both byte boundaries are
rounded out to whole glyphs. Logical damage independently checks against
the presented grid, which may have different contents than the paint target.

## Clipped Unicode labels

When clipping is acceptable, replace the conditional above with
`frame.write_label_clipped(row, text, Style::new())`. This uses the same
ASCII/CJK path. For other text, the ordinary grapheme writer reports both
the end column and whether the whole input fit. The grid already holds
the measured widths, so an exact match can skip segmentation and painting
even if the available width changes, provided the label still fits.

The renderer retains a complete Unicode label only when it paints at least
one column and its UTF-8 length is at most four bytes per grid column.
This bounds the extra copy of long combining sequences. Clipped input
is remeasured so widening can reveal the missing glyphs. Changed clusters
use a full row repaint and ordinary cell comparisons for damage. See the
[two-buffer measurements](results/emoji/reuse.md).
