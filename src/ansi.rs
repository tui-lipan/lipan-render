use std::io::{self, Write};

use crate::{Buffer, Cell, Modifier, TerminalColor as Color};

/// Write the buffer's text and styles as UTF-8 with ANSI cursor and SGR sequences.
///
/// Pass the last successfully presented buffer to send only changes. Pass
/// `None` on first use or after a lost frame. A different rectangle repaints
/// the new area in full. Cells outside it are left to the caller. An unchanged
/// frame emits nothing. On success, any emitted styles have been reset.
///
/// Assumes the destination fits the rectangle, uses absolute cursor coordinates
/// and agrees on glyph widths. Supply normalized rows with one glyph per lead
/// cell. Empty glyphs and glyphs containing control characters become spaces.
/// Hyperlinks, graphics, cursor appearance and palette changes are not emitted.
/// Named and indexed colors refer to the destination's palette.
///
/// Use a buffered writer for files and terminals. The caller owns flushing and
/// should retain this frame as a reference only after a successful flush.
pub fn write_ansi(
    out: &mut impl Write,
    frame: &Buffer,
    previous: Option<&Buffer>,
) -> io::Result<()> {
    let area = frame.area();
    let previous = previous.filter(|old| old.area() == area);
    let mut last = None;
    for y in area.y..area.bottom() {
        let span = match previous {
            Some(old) => match frame.row_damage(old, y) {
                Some(span) => span,
                None => continue,
            },
            None => area.x..area.right(),
        };
        let mut next = None;
        for x in span {
            let cell = &frame[(x, y)];
            if cell.width() == 0 || previous.is_some_and(|old| old[(x, y)] == *cell) {
                continue;
            }
            if next != Some(x) {
                write!(out, "\x1b[{};{}H", y + 1, x + 1)?;
            }
            set_style(out, last, cell)?;
            let text = cell.symbol();
            if text.is_empty() || text.chars().any(char::is_control) {
                for _ in 0..cell.width() {
                    out.write_all(b" ")?;
                }
            } else {
                out.write_all(text.as_bytes())?;
            }
            next = x.checked_add(cell.width());
            last = Some(cell);
        }
    }
    if last.is_some() {
        out.write_all(b"\x1b[0m")?;
    }
    Ok(())
}

fn set_style(out: &mut impl Write, last: Option<&Cell>, cell: &Cell) -> io::Result<()> {
    let old = match last {
        Some(old) if old.modifier == cell.modifier && old.underline == cell.underline => old,
        _ => {
            // Reset paired attributes (bold/dim, blink) together before reapplying.
            out.write_all(b"\x1b[0")?;
            for (flag, code) in [
                (Modifier::BOLD, b";1"),
                (Modifier::DIM, b";2"),
                (Modifier::ITALIC, b";3"),
                (Modifier::SLOW_BLINK, b";5"),
                (Modifier::RAPID_BLINK, b";6"),
                (Modifier::REVERSED, b";7"),
                (Modifier::HIDDEN, b";8"),
                (Modifier::CROSSED_OUT, b";9"),
            ] {
                if cell.modifier.contains(flag) {
                    out.write_all(code)?;
                }
            }
            if cell.modifier.contains(Modifier::UNDERLINED) {
                out.write_all(b";4")?;
                if let Some(shape) = cell.underline.sgr_subparam() {
                    write!(out, ":{shape}")?;
                }
            }
            out.write_all(b"m")?;
            &Cell::EMPTY
        }
    };
    if old.fg != cell.fg {
        color(out, 3, cell.fg)?;
    }
    if old.bg != cell.bg {
        color(out, 4, cell.bg)?;
    }
    if old.terminal_underline_color() != cell.terminal_underline_color() {
        color(out, 5, cell.terminal_underline_color())?;
    }
    Ok(())
}

fn color(out: &mut impl Write, channel: u8, value: Color) -> io::Result<()> {
    let index = match value {
        Color::Reset => return write!(out, "\x1b[{channel}9m"),
        Color::Rgb(r, g, b) => return write!(out, "\x1b[{channel}8;2;{r};{g};{b}m"),
        Color::Indexed(i) => return write!(out, "\x1b[{channel}8;5;{i}m"),
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
    };
    if channel == 5 {
        write!(out, "\x1b[58;5;{index}m")
    } else {
        let base = if index < 8 { channel } else { channel + 6 };
        write!(out, "\x1b[{base}{}m", index % 8)
    }
}
