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
