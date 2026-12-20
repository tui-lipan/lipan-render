use std::io::{self, Write};

use crate::{Buffer, Cell, Modifier, TerminalColor as Color, UnderlineStyle, output, sgr};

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
    let mut changes = output::changes(previous.filter(|old| old.area() == frame.area()), frame);
    changes.graphics = false;
    let mut sink = Ansi {
        out,
        colors: (Color::Reset, Color::Reset),
        underline: Color::Reset,
        shape: UnderlineStyle::Single,
        modifiers: Modifier::empty(),
        first: true,
    };
    if output::draw_changes(&mut sink, changes)? {
        out.write_all(b"\x1b[0m")?;
    }
    Ok(())
}

struct Ansi<'w, W> {
    out: &'w mut W,
    colors: (Color, Color),
    underline: Color,
    modifiers: Modifier,
    shape: UnderlineStyle,
    first: bool,
}
impl<W: Write> output::Presenter for Ansi<'_, W> {
    fn move_to(&mut self, x: u16, y: u16, from: Option<(u16, u16)>) -> io::Result<()> {
        if self.first {
            self.out.write_all(b"\x1b[0m")?;
            self.first = false;
        }
        sgr::move_to(self.out, x, y, from)
    }
    #[inline]
    fn style(&mut self, cell: &Cell, ascii: bool, bytes: &mut [u8; 512]) -> io::Result<usize> {
        if self.modifiers != cell.modifier || self.shape != cell.underline {
            sgr::set_modifiers(self.out, self.modifiers, cell.modifier)?;
            if cell.modifier.contains(Modifier::UNDERLINED) {
                if let Some(shape) = cell.underline.sgr_subparam() {
                    write!(self.out, "\x1b[4:{shape}m")?;
                } else if self.modifiers.contains(Modifier::UNDERLINED)
                    && self.shape != cell.underline
                {
                    self.out.write_all(b"\x1b[4m")?;
                }
            }
            self.modifiers = cell.modifier;
            self.shape = cell.underline;
        }
        if self.underline != cell.terminal_underline_color() {
            self.underline = cell.terminal_underline_color();
            color(self.out, 5, self.underline)?;
        }
        let pair = (cell.fg, cell.bg);
        if pair != self.colors {
            let old = std::mem::replace(&mut self.colors, pair);
            if ascii && let Some(n) = sgr::rgb_prefix(bytes, old, pair) {
                return Ok(n);
            }
            if old.0 != pair.0 {
                color(self.out, 3, pair.0)?;
            }
            if old.1 != pair.1 {
                color(self.out, 4, pair.1)?;
            }
        }
        Ok(0)
    }
    #[inline]
    fn ascii(&mut self, bytes: &[u8], _prefix: usize) -> io::Result<()> {
        self.out.write_all(bytes)
    }
    fn wide(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)
    }
    fn glyph(&mut self, cell: &Cell) -> io::Result<bool> {
        let text = cell.symbol();
        if text.is_empty() || text.chars().any(char::is_control) {
            for _ in 0..cell.width() {
                self.out.write_all(b" ")?;
            }
            return Ok(cell.width() == 1);
        }
        self.out.write_all(text.as_bytes())?;
        Ok(cell.width() == 1 && crate::buffer::glyph_width(text) == 1)
    }
}
#[inline(never)]
fn color(out: &mut impl Write, channel: u8, value: Color) -> io::Result<()> {
    let mut bytes = *b"\x1b[38;2;255;255;255m";
    bytes[2] = b'0' + channel;
    let end = match value {
        Color::Reset => {
            bytes[3] = b'9';
            4
        }
        Color::Rgb(r, g, b) => 6 + sgr::append_components(&mut bytes[6..], [r, g, b]),
        Color::Indexed(i) => {
            bytes[5] = b'5';
            6 + sgr::append_components(&mut bytes[6..], [i])
        }
        named => {
            let index = sgr::named_slot(named).unwrap_or_default();
            if channel == 5 {
                bytes[5] = b'5';
                6 + sgr::append_components(&mut bytes[6..], [index])
            } else if index >= 8 && channel == 4 {
                bytes[2..5].copy_from_slice(&[b'1', b'0', b'0' + index % 8]);
                5
            } else {
                if index >= 8 {
                    bytes[2] += 6;
                }
                bytes[3] = b'0' + index % 8;
                4
            }
        }
    };
    bytes[end] = b'm';
    out.write_all(&bytes[..=end])
}
