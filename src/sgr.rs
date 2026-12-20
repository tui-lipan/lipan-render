//! ANSI cursor and style encoding. These helpers are also used by host presenters.
use crate::{Modifier, TerminalColor as Color};
use std::io::{self, Write};
/// Append semicolon-prefixed color components to an SGR sequence.
/// Reserve four bytes per component. Only the returned prefix is significant.
#[inline]
pub fn append_components<const N: usize>(dst: &mut [u8], components: [u8; N]) -> usize {
    // Every component fits in one four-byte store. Subsequent components or
    // the SGR terminator overwrite any padding after the significant digits.
    static DECIMAL: [([u8; 4], u8); 256] = {
        let mut table = [([0; 4], 0); 256];
        let mut i = 0;
        while i < 256 {
            let v = i as u8;
            let ones = b'0' + v % 10;
            let tens = b'0' + v / 10 % 10;
            table[i] = match v {
                0..=9 => ([b';', ones, 0, 0], 2),
                10..=99 => ([b';', tens, ones, 0], 3),
                _ => ([b';', b'0' + v / 100, tens, ones], 4),
            };
            i += 1;
        }
        table
    };
    let mut len = 0;
    for value in components {
        let (digits, count) = DECIMAL[usize::from(value)];
        dst[len..len + 4].copy_from_slice(&digits);
        len += usize::from(count);
    }
    len
}

/// Apply attributes in SGR order, both after a capture reset and after a terminal delta.
pub fn modifier_sequences(flags: Modifier) -> impl Iterator<Item = &'static str> {
    const SEQUENCES: &[(Modifier, &str)] = &[
        (Modifier::BOLD, "\x1b[1m"),
        (Modifier::DIM, "\x1b[2m"),
        (Modifier::ITALIC, "\x1b[3m"),
        (Modifier::UNDERLINED, "\x1b[4m"),
        (Modifier::SLOW_BLINK, "\x1b[5m"),
        (Modifier::RAPID_BLINK, "\x1b[6m"),
        (Modifier::REVERSED, "\x1b[7m"),
        (Modifier::HIDDEN, "\x1b[8m"),
        (Modifier::CROSSED_OUT, "\x1b[9m"),
    ];
    SEQUENCES
        .iter()
        .filter_map(move |&(flag, sgr)| flags.contains(flag).then_some(sgr))
}

/// Emit changes between two sets of SGR attributes.
pub fn set_modifiers(out: &mut impl Write, old: Modifier, new: Modifier) -> io::Result<()> {
    let removed = old - new;
    let mut added = new - old;
    // SGR 22 cancels both bold and dim, and SGR 25 cancels both blink modes.
    // Reapply the surviving member of either pair after clearing it.
    for (group, off) in [
        (Modifier::BOLD | Modifier::DIM, "\x1b[22m"),
        (Modifier::ITALIC, "\x1b[23m"),
        (Modifier::UNDERLINED, "\x1b[24m"),
        (Modifier::SLOW_BLINK | Modifier::RAPID_BLINK, "\x1b[25m"),
        (Modifier::REVERSED, "\x1b[27m"),
        (Modifier::HIDDEN, "\x1b[28m"),
        (Modifier::CROSSED_OUT, "\x1b[29m"),
    ] {
        if removed.intersects(group) {
            out.write_all(off.as_bytes())?;
            added |= new & group;
        }
    }
    for sequence in modifier_sequences(added) {
        out.write_all(sequence.as_bytes())?;
    }
    Ok(())
}

// Write back to front so a cursor or repeat command takes one write.
fn number(dst: &mut [u8], mut n: u32) -> usize {
    let mut i = dst.len();
    loop {
        i -= 1;
        dst[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            return i;
        }
    }
}

/// Position the cursor, using a short relative movement when possible.
#[inline(never)]
pub fn move_to(out: &mut impl Write, x: u16, y: u16, from: Option<(u16, u16)>) -> io::Result<()> {
    let mut seq = *b"\x1b[65536;65536H";
    let mut i = seq.len() - 1;
    if let Some((col, row)) = from {
        if row == y && col < x {
            seq[i] = b'C';
            let gap = x - col;
            if gap > 1 {
                i = number(&mut seq[..i], u32::from(gap));
            }
            seq[i - 2..i].copy_from_slice(b"\x1b[");
            return out.write_all(&seq[i - 2..]);
        }
        if x == 0 && row.checked_add(1) == Some(y) {
            return out.write_all(b"\x1b[E");
        }
    }
    if x > 0 {
        i = number(&mut seq[..i], u32::from(x) + 1) - 1;
        seq[i] = b';';
    }
    i = number(&mut seq[..i], u32::from(y) + 1) - 2;
    seq[i..i + 2].copy_from_slice(b"\x1b[");
    out.write_all(&seq[i..])
}

/// Return the slot of a named terminal color. Callers handle extended
/// colors and the terminal default separately.
pub fn named_slot(value: Color) -> Option<u8> {
    Some(match value {
        Color::Reset | Color::Rgb(..) | Color::Indexed(_) => return None,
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
    })
}
/// Pack a foreground gradient with its text when no background change intervenes.
/// Returns `None` if fewer than nineteen bytes are available or the change
/// needs a different encoding. The returned length excludes any text.
#[inline]
pub fn rgb_prefix(bytes: &mut [u8], old: (Color, Color), new: (Color, Color)) -> Option<usize> {
    if bytes.len() >= 19
        && old.1 == new.1
        && let Color::Rgb(r, g, b) = new.0
    {
        bytes[..6].copy_from_slice(b"\x1b[38;2");
        let end = 6 + append_components(&mut bytes[6..], [r, g, b]);
        bytes[end] = b'm';
        Some(end + 1)
    } else {
        None
    }
}

/// Repeat the preceding character on destinations that support REP.
pub fn repeat_last(out: &mut impl Write, count: u16) -> io::Result<()> {
    if count == 0 {
        return Ok(());
    }
    let mut seq = *b"\x1b[65535b";
    let i = number(&mut seq[..7], u32::from(count)) - 2;
    seq[i..i + 2].copy_from_slice(b"\x1b[");
    out.write_all(&seq[i..])
}
