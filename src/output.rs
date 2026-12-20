//! Scan terminal updates and encode contiguous runs for a custom presenter.
//!
//! Use [`crate::write_ansi`] for plain ANSI. These lower-level operations
//! let a host apply console policy, cursor positioning and graphic overrides.
//! Custom presenters are responsible for handling untrusted cell contents.
use std::io;

use crate::buffer::{AsciiDamage, Output};
use crate::{Buffer, Cell, Rect, TerminalColor as Color};

/// Compare only the channels the terminal will receive. When graphics release a covered
/// column its text has to be emitted even if the underlying logical cell did not change.
pub fn changes<'a>(previous: Option<&'a Buffer>, next: &'a Buffer) -> Changes<'a> {
    changes_in(previous, next, next.area())
}

/// Scan the intersection with a caller-supplied, glyph-aligned region.
pub fn changes_in<'a>(previous: Option<&'a Buffer>, next: &'a Buffer, area: Rect) -> Changes<'a> {
    Changes::in_area(previous, next, area)
}

/// Resolve the two strides and the graphics instructions once per row.
/// Keep row setup out of the encoder loop, which consumes one change at a time.
///
/// By default, changes to underline shape are visible. A presenter that
/// draws only single underlines can use [`Changes::<false>::in_area`].
pub struct Changes<'a, const UNDERLINE_SHAPES: bool = true> {
    pub(crate) graphics: bool,
    previous: Option<&'a Buffer>,
    next: &'a Buffer,
    area: Rect,
    y: u16,
    column: usize,
    cells: &'a [Cell],
    old: Option<&'a [Cell]>,
    before: &'a [Output],
    after: &'a [Output],
}

impl<'a, const SHAPES: bool> Changes<'a, SHAPES> {
    /// Compare a glyph-aligned region using the presenter's underline support.
    /// This affects only output equality. Logical damage, underline presence
    /// and terminal underline color are always preserved.
    pub fn in_area(previous: Option<&'a Buffer>, next: &'a Buffer, area: Rect) -> Self {
        let area = area.intersection(next.area());
        let previous = previous.filter(|buf| buf.area().intersection(area) == area);

        Self {
            graphics: true,
            previous,
            next,
            area,
            y: area.y,
            column: 0,
            cells: &[],
            old: None,
            before: &[],
            after: &[],
        }
    }

    /// An absent old row means every cell must be sent. Only consume
    /// cached bytes if no graphics instructions override individual cells.
    #[inline]
    fn take_ascii_row(&mut self) -> Option<&'a [u8]> {
        if self.column != 1
            || self.old.is_some()
            || !self.before.is_empty()
            || !self.after.is_empty()
            || self.area.width != self.next.area().width
        {
            return None;
        }
        let bytes = self.next.ascii_row(self.y)?;
        // The entire span bypasses the per-cell printable-byte check.
        if !bytes
            .iter()
            .fold(true, |ok, b| ok & matches!(b, b' '..=b'~'))
        {
            return None;
        }
        self.column = self.cells.len();
        Some(bytes)
    }

    #[inline(never)]
    fn advance_row(&mut self) -> Option<()> {
        if !self.cells.is_empty() {
            self.y = self.y.checked_add(1)?;
        }
        if self.area.is_empty() || self.y >= self.area.bottom() {
            return None;
        }
        self.column = 0;
        let row = |buf: &'a Buffer| {
            let start = buf.index_of(self.area.x, self.y);
            &buf.as_slice()[start..start + usize::from(self.area.width)]
        };
        let actions = |buf: &'a Buffer| {
            buf.output_row(self.y)
                .get(usize::from(self.area.x - buf.area().x)..)
                .unwrap_or_default()
        };
        self.cells = row(self.next);
        self.old = self.previous.map(row);
        if self.graphics {
            self.before = self.previous.map_or(&[][..], actions);
            self.after = actions(self.next);
        }
        // Text rows often change at just one column. Find both edges with
        // paired slices so the encoder loop only visits the changed range.
        if self.before.is_empty()
            && self.after.is_empty()
            && let Some(old) = self.old
        {
            let range = if let Some(previous) = self.previous
                && previous.area() == self.next.area()
                && self.area.width == self.next.area().width
                && let Some(changes) = previous
                    .ascii_damage_for::<SHAPES>(self.next, usize::from(self.y - self.next.area().y))
            {
                match changes {
                    AsciiDamage::All => {
                        self.old = None;
                        return Some(());
                    }
                    AsciiDamage::Inspect(range) => range,
                }
            } else {
                0..self.cells.len()
            };
            let end = range.end;
            self.column = range.start
                + unchanged::<SHAPES>(old[range.clone()].iter().zip(&self.cells[range]));
            if self.column < end {
                let end = last_change::<SHAPES>(&old[..end], &self.cells[..end], self.column);
                self.cells = &self.cells[..end];
            } else {
                self.column = self.cells.len();
            }
        }
        Some(())
    }
}

fn unchanged<'a, const SHAPES: bool>(
    mut cells: impl Iterator<Item = (&'a Cell, &'a Cell)>,
) -> usize {
    let mut count = 0;
    while let Some((old, new)) = cells.next() {
        if !old.same_plain_output(new) {
            if old.same_output_for::<SHAPES>(new) {
                count += 1 + cells
                    .take_while(|(a, b)| a.same_output_for::<SHAPES>(b))
                    .count();
            }
            break;
        }
        count += 1;
    }
    count
}

#[inline(never)]
fn last_change<const SHAPES: bool>(old: &[Cell], new: &[Cell], first: usize) -> usize {
    let tail = first + 1;
    let suffix = old[tail..].iter().zip(&new[tail..]);
    new.len() - unchanged::<SHAPES>(suffix.rev())
}

impl<'a, const SHAPES: bool> Iterator for Changes<'a, SHAPES> {
    type Item = (u16, u16, &'a Cell);
    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            while self.column == self.cells.len() {
                self.advance_row()?;
            }
            let i = self.column;
            self.column += 1;
            let cell = &self.cells[i];
            let x = self.area.x + i as u16;
            if !self.before.is_empty() || !self.after.is_empty() {
                if let Some(cell) =
                    graphic_change::<SHAPES>(self.old, cell, self.before, self.after, i)
                {
                    return Some((x, self.y, cell));
                }
            } else if cell.width() != 0 {
                if let Some(prior) = self.old
                    && prior[i].ascii() == cell.ascii()
                    && prior[i].same_output_for::<SHAPES>(cell)
                {
                    continue;
                }
                return Some((x, self.y, cell));
            }
        }
    }
}

#[inline(never)]
fn graphic_change<'a, const SHAPES: bool>(
    previous: Option<&[Cell]>,
    next: &'a Cell,
    before: &[Output],
    after: &'a [Output],
    column: usize,
) -> Option<&'a Cell> {
    let cell = match after.get(column) {
        Some(Output::Skip) => return None,
        #[cfg(feature = "graphics")]
        Some(Output::Force) => return (next.width() != 0).then_some(next),
        #[cfg(feature = "graphics")]
        Some(Output::Command(cell)) => cell.as_ref(),
        _ => next,
    };
    if cell.width() == 0 {
        return None;
    }
    if let Some(old) = previous {
        let prior = match before.get(column) {
            Some(Output::Skip) => return Some(cell),
            #[cfg(feature = "graphics")]
            Some(Output::Command(cell)) => cell.as_ref(),
            _ => &old[column],
        };
        if prior.same_output_for::<SHAPES>(cell) {
            return None;
        }
    }
    Some(cell)
}

/// Output adapter for the run scanner. All positions are zero-based.
pub trait Presenter {
    /// Move to a new run. The previous position is absent if uncertain.
    fn move_to(&mut self, x: u16, y: u16, from: Option<(u16, u16)>) -> io::Result<()>;
    /// Apply rendition. For an ASCII run a prefix such as an RGB change
    /// may be placed in `bytes`. Return its length, leaving room for text.
    fn style(&mut self, cell: &Cell, ascii: bool, bytes: &mut [u8; 512]) -> io::Result<usize>;
    /// Emit ASCII bytes, including any prefix supplied by `style`.
    fn ascii(&mut self, bytes: &[u8], prefix: usize) -> io::Result<()>;
    /// Emit a run of double-width CJK glyphs.
    fn wide(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Emit a single glyph or a host command. Return true only if
    /// the cursor is known to have advanced by one column.
    fn glyph(&mut self, cell: &Cell) -> io::Result<bool>;
}

/// Emit an ordered sequence of lead cells. Returns whether any were drawn.
pub fn draw_cells<'a>(
    sink: &mut impl Presenter,
    cells: impl Iterator<Item = (u16, u16, &'a Cell)>,
) -> io::Result<bool> {
    draw_runs(sink, cells, |_| None)
}

/// Emit changed cells, using tracked ASCII rows directly when possible.
/// Returns whether any cells were drawn.
pub fn draw_changes<const SHAPES: bool>(
    sink: &mut impl Presenter,
    changes: Changes<'_, SHAPES>,
) -> io::Result<bool> {
    draw_runs(sink, changes, Changes::take_ascii_row)
}

// Compare the original channels conservatively. Equal backgrounds can
// resolve differently depending on which cell owns the paint.
#[inline(always)]
fn same_inks(first: &Cell, cell: &Cell, underline: Color) -> bool {
    cell.fg == first.fg
        && cell.bg == first.bg
        && cell.solid_background == first.solid_background
        && cell.terminal_underline_color() == underline
}

fn draw_runs<'a, I: Iterator<Item = (u16, u16, &'a Cell)>>(
    sink: &mut impl Presenter,
    mut cells: I,
    take_run: impl Fn(&mut I) -> Option<&'a [u8]>,
) -> io::Result<bool> {
    let mut next = None;
    let mut after_wide = false;
    let mut current = cells.next();
    let painted = current.is_some();
    let mut bytes = [0; 512];
    while let Some((x, y, cell)) = current {
        let width = cell.width();
        if next != Some((x, y)) || (after_wide && width != 2) {
            sink.move_to(x, y, if after_wide { None } else { next })?;
        }
        let modifiers = cell.modifier;
        let underline = cell.terminal_underline_color();
        let ascii = cell
            .ascii()
            .filter(|b| width == 1 && matches!(b, b' '..=b'~'));
        let prefix = sink.style(cell, ascii.is_some(), &mut bytes)?;
        if ascii.is_some()
            && let Some(run) = take_run(&mut cells)
        {
            if prefix != 0 {
                sink.ascii(&bytes[..prefix], prefix)?;
            }
            for part in run.chunks(bytes.len()) {
                sink.ascii(part, 0)?;
            }
            next = Some((x.saturating_add(run.len() as u16), y));
            after_wide = false;
            current = cells.next();
            continue;
        }
        current = cells.next();
        if let Some(byte) = ascii {
            bytes[prefix] = byte;
            let mut n = 1;
            let plain =
                (cell.fg == Color::Reset) & (cell.bg == Color::Reset) & (underline == Color::Reset);
            while let Some((cx, cy, c)) = current
                && prefix + n < bytes.len()
                && let Some(b @ b' '..=b'~') = c.ascii()
                && (cx == x.saturating_add(n as u16))
                    & (cy == y)
                    & (c.width() == 1)
                    & (c.modifier == modifiers)
                    & (c.underline == cell.underline)
                && if plain {
                    (c.fg == Color::Reset)
                        & (c.bg == Color::Reset)
                        & (c.underline_color == Color::Reset)
                } else {
                    same_inks(cell, c, underline)
                }
            {
                bytes[prefix + n] = b;
                n += 1;
                current = cells.next();
            }
            sink.ascii(&bytes[..prefix + n], prefix)?;
            next = Some((x.saturating_add(n as u16), y));
            after_wide = false;
            continue;
        }
        if width == 2
            && let Some(wide) = cell.cjk()
        {
            bytes[..3].copy_from_slice(wide);
            let mut n = 3;
            let mut end = x.saturating_add(2);
            while let Some((cx, cy, c)) = current
                && n + 3 <= bytes.len()
                && (cx == end)
                    & (cy == y)
                    & (c.width() == 2)
                    & (c.modifier == modifiers)
                    & (c.underline == cell.underline)
                && let Some(w) = c.cjk()
                && same_inks(cell, c, underline)
            {
                bytes[n..n + 3].copy_from_slice(w);
                n += 3;
                end = end.saturating_add(2);
                current = cells.next();
            }
            sink.wide(&bytes[..n])?;
            next = Some((end, y));
            after_wide = true;
            continue;
        }
        after_wide = width == 2;
        next = sink.glyph(cell)?.then_some((x.saturating_add(1), y));
    }
    Ok(painted)
}
