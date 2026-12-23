# lipan-render

Paint Unicode terminal cells, find changes between frames and emit ANSI
updates from Rust. You supply the grid size and the output writer. The
library uses safe Rust and runs without a UI framework, PTY or terminal
emulator. It requires Rust 1.96 or later.

```toml
[dependencies]
lipan-render = "0.1.2"
```

## Draw a frame

```rust
use lipan_render::{Buffer, Rect, Style, TerminalColor, write_ansi};
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let area = Rect::new(0, 0, 24, 2);
    let mut first = Buffer::empty(area);
    let ink = Style::new().fg(TerminalColor::Green);
    first.set_string(0, 0, "東京  1/2", ink);

    let mut out = io::BufWriter::new(io::stdout().lock());
    write_ansi(&mut out, &first, None)?;
    out.flush()?;

    let mut next = first.clone();
    next.set_string(6, 0, "2", ink);
    assert_eq!(next.row_damage(&first, 0), Some(6..7));
    write_ansi(&mut out, &next, Some(&first))?;
    out.flush()
}
```

Coordinates start at zero and include the rectangle's origin. Bounds are
half-open. A wide glyph has one lead cell and one or more continuations.
Use `set_string` for text or `put` for a glyph whose display width is already
known. After direct edits that change glyph widths, call `normalize` on
the affected area. Limit grid dimensions and text sizes before accepting
input from an untrusted source.

## Recycle storage

For complete paints, keep two buffers and swap them after a successful
presentation. The scratch grid can be two generations old. A match against
it saves writes. Damage still compares against the last presented frame.

```rust
use lipan_render::{Buffer, Frame, Rect, Style, write_ansi};
use std::io::{self, Write};

fn paint(out: &mut impl Write) -> io::Result<()> {
    let area = Rect::new(0, 0, 12, 1);
    let mut shown = Buffer::empty(area);
    let mut scratch = Buffer::empty(area);
    for (i, label) in ["東京 1", "東京 2", "東京 ✓"].iter().enumerate() {
        let mut frame = Frame::fresh(&mut scratch);
        let ink = Style::new();
        if !frame.try_write_label(area, label, ink) {
            frame.buffer_mut().set_string(0, 0, label, ink);
        }
        frame.buffer_mut(); // Finish any deferred background fill.
        write_ansi(out, &scratch, (i > 0).then_some(&shown))?;
        out.flush()?;
        std::mem::swap(&mut scratch, &mut shown);
    }
    Ok(())
}
```

Use `try_write_label` for a single fitting label on the next untouched row.
It handles printable ASCII and selected two-column CJK letters. The check
mark above takes the general Unicode path. A declined write leaves the row
available for your own clipping or wrapping policy. For known printable
ASCII, `write_ascii` remains the direct path.

If clipping is the desired policy, the development version also offers
`frame.write_label_clipped(area, label, ink)`. It clips at whole graphemes
and can reuse complete Unicode labels on recycled rows. See the
[paint times and memory costs](https://github.com/tui-lipan/lipan-render/blob/main/docs/results/emoji/reuse.md).

On lost output, redraw with `None`. After a resize the host clears uncovered
areas. Logical damage includes changes to links and coverage. ANSI output
only sends visible changes. It assumes absolute cursor positioning, a
compatible palette and agreement on glyph widths. It filters control
characters in cell text and omits hyperlinks, graphics and cursor state.
The optional `graphics` feature provides storage for a host's trusted
graphics commands. Low-level presenters must enforce their own output policy.

## Replay a session

From this repository, pipe an 80×24 raw PTY recording through
[lipan-vt](https://github.com/tui-lipan/lipan-vt) into a pair of renderer
grids. Or let [lipan-pty](https://github.com/tui-lipan/lipan-pty) run a
short, fixed command on Unix or Windows.

```sh
cargo run --locked --quiet --example replay < session.vt > frames.ansi
cargo run --locked --quiet --example replay -- --pty > sample.ansi
```

The [example](https://github.com/tui-lipan/lipan-render/blob/main/examples/replay.rs)
uses the emulator's damaged rows and produces visible text and style updates
at read boundaries. It omits timing, input handling, scrollback and device
replies. Both companion libraries are development dependencies.

## Further reading

- [API documentation](https://docs.rs/lipan-render)
- [Design and integration](https://github.com/tui-lipan/lipan-render/blob/main/docs/design.md)
- [Benchmarks](https://github.com/tui-lipan/lipan-render/tree/main/benches) and [qualification](https://github.com/tui-lipan/lipan-render/tree/main/qualification)
- [Mixed-width results on AMD, Intel and Apple Silicon](https://github.com/tui-lipan/lipan-render/tree/main/docs/results/mixed)
- [Paired processor trials and the termbox2 comparison](https://github.com/tui-lipan/lipan-render/blob/main/docs/processors.md)
- [Grid and application measurements](https://github.com/tui-lipan/lipan-render/tree/main/docs/results)
- [Contributing](https://github.com/tui-lipan/lipan-render/blob/main/CONTRIBUTING.md)
- [MPL-2.0](https://github.com/tui-lipan/lipan-render/blob/main/LICENSE) and [attribution](https://github.com/tui-lipan/lipan-render/blob/main/NOTICE.md)
