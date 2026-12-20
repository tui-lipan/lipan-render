//! Replay an 80×24 raw PTY recording as ANSI frame changes, without a UI or a live PTY.
//!
//! ```sh
//! cargo run --quiet --example replay < session.vt > frames.ansi
//! cargo run --quiet --example replay -- --pty > sample.ansi
//! ```
//!
//! Each read is a presentation opportunity. This reproduces the visible text,
//! colors and supported attributes. It omits timing, cursor state, graphics,
//! OSC side effects and scrollback. Named colors use the destination's palette.
//! The destination must agree on character widths and grapheme clustering.

use std::io::{self, BufRead, Write};

use lipan_render::{Buffer, Modifier, Rect, Style, TerminalColor, UnderlineStyle, write_ansi};
use lipan_vt::{CellAttrs as Attr, CellColor, Terminal, TerminalDamage};

const SCREEN: Rect = Rect::new(0, 0, 80, 24);

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    #[cfg(any(unix, windows))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--pty")) {
        return sample_pty(&mut out);
    }
    replay(io::stdin().lock(), &mut out)
}

/// Use a fixed, noninteractive child. Interactive sessions also need an
/// input loop, device replies, resize handling and a shutdown policy.
#[cfg(any(unix, windows))]
fn sample_pty(out: &mut impl Write) -> io::Result<()> {
    use lipan_pty::{Command, PtySize, open};
    let (master, slave) = open(PtySize::new(SCREEN.width, SCREEN.height))?;
    #[cfg(unix)]
    let mut command = Command::new("/bin/sh");
    #[cfg(unix)]
    command.args([
        "-c",
        r"printf '[32mLipan PTY[0m
'",
    ]);
    #[cfg(windows)]
    let mut command = Command::new("cmd.exe");
    #[cfg(windows)]
    command.args(["/d", "/c", "echo", "Lipan PTY"]);
    let mut child = slave.spawn(command)?;
    replay(io::BufReader::new(master), out)?;
    if !child.wait()?.success() {
        return Err(io::Error::other("sample child failed"));
    }
    Ok(())
}

#[cfg(any(unix, windows))]
#[test]
fn live_pty_reaches_the_ansi_frame() {
    let mut output = Vec::new();
    sample_pty(&mut output).unwrap();
    let mut check = Terminal::new(SCREEN.height, SCREEN.width, 0);
    check.feed(&output);
    assert!(check.text().contains("Lipan PTY"));
}

fn replay(mut input: impl BufRead, out: &mut impl Write) -> io::Result<()> {
    let mut vt = Terminal::new(SCREEN.height, SCREEN.width, 0);
    let mut frame = Buffer::empty(SCREEN);
    let mut previous = Buffer::empty(SCREEN);
    let mut first = true;
    let mut stale = [false; SCREEN.height as usize];
    let mut glyph = String::new();
    loop {
        let bytes = match input.fill_buf() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        let n = bytes.len();
        if n == 0 {
            if !vt.sync_pending() {
                return Ok(());
            }
            vt.flush_sync(|_| {});
        } else {
            vt.feed(bytes);
            input.consume(n);
            if vt.sync_pending() {
                continue;
            }
        }
        // The reused buffer is two generations old. Repaint the union of
        // changes since its last use, even on a read that only moved the cursor.
        let mut changed = [false; SCREEN.height as usize];
        match vt.take_damage() {
            TerminalDamage::None => {}
            TerminalDamage::Full => changed.fill(true),
            TerminalDamage::Rows(rows) => {
                for row in rows {
                    changed[usize::from(row.row)] = true;
                }
            }
        }
        for y in 0..SCREEN.height {
            if changed[usize::from(y)] || stale[usize::from(y)] {
                paint_row(&vt, &mut frame, y, &mut glyph);
            }
        }
        stale = changed;
        write_ansi(out, &frame, (!first).then_some(&previous))?;
        out.flush()?;
        if n == 0 {
            return Ok(());
        }
        first = false;
        std::mem::swap(&mut previous, &mut frame);
    }
}

fn paint_row(vt: &Terminal, frame: &mut Buffer, y: u16, glyph: &mut String) {
    frame.clear(Rect::new(0, y, SCREEN.width, 1));
    let row = vt.row(vt.history_size() + usize::from(y)).unwrap();
    for (x, cell) in row.cells().iter().enumerate() {
        let attrs = cell.attributes();
        if attrs.intersects(Attr::SPACERS)
            || (cell.character() == ' '
                && cell.combining().is_empty()
                && attrs == Attr::empty()
                && cell.foreground() == CellColor::FOREGROUND
                && cell.background() == CellColor::BACKGROUND
                && cell.underline().is_none())
        {
            continue;
        }
        let mut style = Style::default()
            .fg(color(cell.foreground()))
            .bg(color(cell.background()));
        for (attr, modifier) in [
            (Attr::BOLD, Modifier::BOLD),
            (Attr::DIM, Modifier::DIM),
            (Attr::ITALIC, Modifier::ITALIC),
            (Attr::ALL_UNDERLINES, Modifier::UNDERLINED),
            (Attr::INVERSE, Modifier::REVERSED),
            (Attr::HIDDEN, Modifier::HIDDEN),
            (Attr::STRIKEOUT, Modifier::CROSSED_OUT),
        ] {
            if attrs.intersects(attr) {
                style = style.add_modifier(modifier);
            }
        }
        if let Some(ink) = cell.underline() {
            style = style.underline_color(color(ink));
        }

        // Preserve the emulator's width instead of measuring a glyph twice.
        glyph.clear();
        glyph.push(cell.character());
        glyph.extend(cell.combining());
        let width = if attrs.contains(Attr::WIDE_CHAR) {
            2
        } else {
            1
        };
        frame.put(x as u16, y, glyph, width, style);
        if attrs.intersects(Attr::ALL_UNDERLINES) {
            frame[(x as u16, y)].underline = if attrs.contains(Attr::DOUBLE_UNDERLINE) {
                UnderlineStyle::Double
            } else if attrs.contains(Attr::UNDERCURL) {
                UnderlineStyle::Curly
            } else if attrs.contains(Attr::DOTTED_UNDERLINE) {
                UnderlineStyle::Dotted
            } else if attrs.contains(Attr::DASHED_UNDERLINE) {
                UnderlineStyle::Dashed
            } else {
                UnderlineStyle::Single
            };
        }
    }
}

fn color(ink: CellColor) -> TerminalColor {
    match ink {
        CellColor::Rgb(r, g, b) => TerminalColor::Rgb(r, g, b),
        CellColor::Indexed(i) => TerminalColor::Indexed(i),
        // The first sixteen named colors have the ANSI slot as discriminant.
        CellColor::Named(name) if (name as u16) < 16 => TerminalColor::Indexed(name as u8),
        CellColor::Named(_) => TerminalColor::Reset,
    }
}

#[test]
fn replay_discards_controls_and_commits_unfinished_sync_at_eof() {
    // One byte per read exercises repeated buffer swaps and split UTF-8.
    let bytes = "\x1b[3;1Hkeep\x1b[1;1Hold\r\x1b[?2026h\x1b[2K\x1b[4:3;38;2;1;2;3m界e\u{301}\x1b]52;c;dGVzdA==\x07";
    let mut out = Vec::new();
    replay(io::BufReader::with_capacity(1, bytes.as_bytes()), &mut out).unwrap();
    let mut screen = Terminal::new(SCREEN.height, SCREEN.width, 0);
    screen.feed(&out);
    assert!(screen.drain_clipboard_events().is_empty());
    assert!(!screen.sync_pending());
    assert_eq!(screen.row(2).unwrap().cells()[0].character(), 'k');
    let row = screen.row(0).unwrap();
    assert_eq!(row.cells()[0].character(), '界');
    assert_eq!(row.cells()[0].foreground(), CellColor::Rgb(1, 2, 3));
    assert!(row.cells()[0].attributes().contains(Attr::UNDERCURL));
    assert_eq!(row.cells()[2].character(), 'e');
    assert_eq!(row.cells()[2].combining(), &['\u{301}']);
}
