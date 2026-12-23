//! Row-major paint target. Store widths at write time, including widths supplied by a PTY.
//! Cell-local effects can edit symbols directly. Finish those writes with `normalize` before
//! the affected rows enter the retained frame.

use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;

use unicode_segmentation::{Graphemes, UnicodeSegmentation};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::layout::{Position, Rect};
use super::style::{Color, Modifier, Style};
use super::text::{Line, Span};
use crate::{Hyperlink, UnderlineStyle};

/// Single, unambiguous two-column letters. Leave clusters, emoji and
/// variation selectors to explicit cursor positioning.
pub fn is_cjk_double_width(symbol: &str) -> bool {
    symbol.len() == 3 && symbol.chars().next().is_some_and(is_cjk_letter)
}

#[inline]
fn is_cjk_letter(ch: char) -> bool {
    matches!(
        ch,
        'ぁ'..='ゖ'
        | 'ァ'..='ヺ'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '가'..='힣'
    )
}

/// Whether every byte of `text` is printable ASCII, which makes it exactly one cell per byte.
#[inline]
pub fn is_printable_ascii(text: &str) -> bool {
    // Reduce a row in parallel while retaining an early exit on long
    // mixed input (e.g. paragraphs with a control near the beginning).
    text.as_bytes().chunks(256).all(|part| {
        part.iter()
            .fold(true, |valid, b| valid & matches!(b, b' '..=b'~'))
    })
}

// Validate the single-byte glyphs once at compile time. Hosts and captures
// read these strings for every cell, including blank ones.
const ASCII: [&str; 128] = {
    const BYTES: [[u8; 1]; 128] = {
        let mut bytes = [[0]; 128];
        let mut i = 0;
        while i < bytes.len() {
            bytes[i] = [i as u8];
            i += 1;
        }
        bytes
    };
    let mut symbols = [""; 128];
    let mut i = 0;
    while i < symbols.len() {
        if let Ok(symbol) = std::str::from_utf8(&BYTES[i]) {
            symbols[i] = symbol;
        }
        i += 1;
    }
    symbols
};

// Keep the common case small. Cloning long emoji clusters or graphics payloads shares their bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Glyph {
    Ascii(u8),
    Cjk([u8; 3]),
    Inline {
        bytes: [u8; 14],
        len: u8,
    },
    Long(Arc<String>),
    #[cfg(feature = "graphics")]
    Command(Arc<String>),
}

impl Glyph {
    const SPACE: Self = Self::Ascii(b' ');

    fn new(symbol: &str) -> Self {
        if let [byte] = symbol.as_bytes() {
            return Self::Ascii(*byte);
        }
        if let [a, b, c] = symbol.as_bytes()
            && is_cjk_double_width(symbol)
        {
            return Self::Cjk([*a, *b, *c]);
        }
        let mut bytes = [b' '; 14];
        if symbol.len() > bytes.len() {
            return Self::Long(Arc::new(symbol.to_owned()));
        }
        bytes[..symbol.len()].copy_from_slice(symbol.as_bytes());
        Self::Inline {
            bytes,
            len: symbol.len() as u8,
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Self::Ascii(byte) => ASCII[usize::from(*byte)],
            Self::Cjk(bytes) => std::str::from_utf8(bytes).unwrap_or_default(),
            Self::Inline { bytes, len } => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or_default()
            }
            Self::Long(text) => text,
            #[cfg(feature = "graphics")]
            Self::Command(text) => text,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Occupancy {
    Lead(u16),
    Continuation(u16),
}

/// Output instructions used by native graphics. They do not determine glyph width.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Output {
    #[default]
    Normal,
    Skip,
    #[cfg(feature = "graphics")]
    Force,
    #[cfg(feature = "graphics")]
    Underlay(Box<Cell>),
    #[cfg(feature = "graphics")]
    Command(Box<Cell>),
}

/// One grid position. A wide glyph occupies a lead and continuations.
/// For a continuation [Cell::width] is zero and [Cell::offset] locates its lead.
#[derive(Debug, Eq)]
pub struct Cell {
    glyph: Glyph,
    occupancy: Occupancy,
    pub fg: Color,
    pub bg: Color,
    pub modifier: Modifier,
    pub underline_color: Color,
    pub underline: UnderlineStyle,
    pub pane_color: bool,
    pub link: Option<Arc<Hyperlink>>,
    pub transparent: bool,
    /// A visible background pulse needs a concrete color even at its trough.
    pub solid_background: bool,
}

impl PartialEq for Cell {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        // Scan the ordinary case in the damage loop. Keep linked cells
        // and multi-byte glyphs on the general comparison path.
        if let (Glyph::Ascii(a), Glyph::Ascii(b), None, None) =
            (&self.glyph, &other.glyph, &self.link, &other.link)
        {
            return a == b && self.same_attributes(other);
        }
        self.same_extended(other)
    }
}

impl Cell {
    #[inline(never)]
    fn same_extended(&self, other: &Self) -> bool {
        self.glyph == other.glyph && self.same_attributes(other) && self.link == other.link
    }

    #[inline(always)]
    fn same_attributes(&self, other: &Self) -> bool {
        self.same_paint_attributes(other)
            && self.transparent == other.transparent
            && self.underline == other.underline
            && self.underline_color == other.underline_color
            && self.pane_color == other.pane_color
    }
}

impl Clone for Cell {
    fn clone(&self) -> Self {
        Self {
            glyph: self.glyph.clone(),
            link: self.link.clone(),
            ..*self
        }
    }

    fn clone_from(&mut self, source: &Self) {
        // Retaining a painted row usually copies unlinked ASCII, including blanks.
        // Keep the shared glyph and link clones out of that inner loop.
        if let (Glyph::Ascii(byte), None) = (&source.glyph, &source.link) {
            *self = Self {
                glyph: Glyph::Ascii(*byte),
                link: None,
                ..*source
            };
        } else {
            *self = source.clone();
        }
    }
}

impl Default for Cell {
    fn default() -> Self {
        Self::EMPTY
    }
}

pub fn glyph_width(symbol: &str) -> u16 {
    if symbol.len() == 1 {
        return 1;
    }
    u16::try_from(symbol.width()).unwrap_or(u16::MAX)
}

/// A contiguous run of single-column bytes or one indivisible Unicode cluster.
pub enum TextRun<'a> {
    Ascii(&'a [u8]),
    Cluster(&'a str, u16),
}

impl<'a> TextRun<'a> {
    #[inline]
    pub fn next(text: &mut Graphemes<'a>, limit: u16) -> Option<Self> {
        if limit == 0 {
            return None;
        }
        loop {
            let rest = text.as_str();
            let bytes = rest.as_bytes();
            if matches!(bytes.first(), Some(b' '..=b'~')) {
                // The final ASCII base before a non-ASCII byte may belong to a larger
                // cluster, even if its combining mark falls beyond the column limit.
                let count = usize::from(limit).min(bytes.len());
                let len = bytes[..(count + 1).min(bytes.len())]
                    .iter()
                    .position(|b| !matches!(b, b' '..=b'~'))
                    .map_or(count, |i| i.saturating_sub(1));
                if len > 0 {
                    *text = rest[len..].graphemes(true);
                    return Some(Self::Ascii(&bytes[..len]));
                }
            }
            let symbol = text.next()?;
            let first = symbol.chars().next()?;
            let width = if first.len_utf8() == symbol.len() {
                // A control character has no display width.
                first.width().unwrap_or_default() as u16
            } else if symbol.chars().any(char::is_control) {
                continue;
            } else {
                glyph_width(symbol)
            };
            if width > 0 {
                return Some(Self::Cluster(symbol, width));
            }
        }
    }

    #[inline]
    pub fn width(&self) -> u16 {
        match self {
            Self::Ascii(bytes) => bytes.len() as u16,
            Self::Cluster(_, width) => *width,
        }
    }
}

impl Cell {
    pub const EMPTY: Self = Self {
        glyph: Glyph::SPACE,
        occupancy: Occupancy::Lead(1),
        fg: Color::Reset,
        bg: Color::Reset,
        modifier: Modifier::empty(),
        underline_color: Color::Reset,
        underline: UnderlineStyle::Single,
        pane_color: false,
        link: None,
        transparent: false,
        solid_background: false,
    };

    // Only these four style channels can change on an empty cell. Keep
    // occupancy, links and flags constant in the inner loops of large fills.
    #[inline(always)]
    fn styled_ascii(byte: u8, style: Style) -> Self {
        Self {
            glyph: Glyph::Ascii(byte),
            fg: style.fg.unwrap_or(Color::Reset),
            bg: style.bg.unwrap_or(Color::Reset),
            underline_color: style.underline_color.unwrap_or(Color::Reset),
            modifier: style.add_modifier - style.sub_modifier,
            ..Self::EMPTY
        }
    }

    pub fn new(symbol: &str) -> Self {
        let mut cell = Self::EMPTY;
        cell.set_symbol(symbol);
        cell
    }
    pub fn reset(&mut self) {
        *self = Self::EMPTY;
    }
    #[inline]
    pub fn ascii(&self) -> Option<u8> {
        match self.glyph {
            Glyph::Ascii(byte) => Some(byte),
            _ => None,
        }
    }

    #[inline]
    pub fn cjk(&self) -> Option<&[u8; 3]> {
        match &self.glyph {
            Glyph::Cjk(bytes) => Some(bytes),
            _ => None,
        }
    }

    #[inline]
    pub fn symbol(&self) -> &str {
        self.glyph.as_str()
    }
    #[inline]
    pub fn width(&self) -> u16 {
        match self.occupancy {
            Occupancy::Lead(width) => width,
            Occupancy::Continuation(_) => 0,
        }
    }
    #[inline]
    pub fn offset(&self) -> u16 {
        match self.occupancy {
            Occupancy::Lead(_) => 0,
            Occupancy::Continuation(offset) => offset,
        }
    }
    #[cfg(feature = "graphics")]
    pub fn replace_glyph(&mut self, symbol: &str) {
        self.glyph = Glyph::new(symbol);
    }
    pub fn set_symbol(&mut self, symbol: &str) -> &mut Self {
        self.set_symbol_width(symbol, glyph_width(symbol))
    }
    #[inline]
    /// Replace the lead glyph only. Use [Buffer::put] to update its continuations too.
    pub fn set_symbol_width(&mut self, symbol: &str, width: u16) -> &mut Self {
        self.set_glyph(Glyph::new(symbol), width.max(1))
    }
    pub fn copy_glyph_from(&mut self, source: &Self) {
        self.set_glyph(source.glyph.clone(), source.width().max(1));
    }
    fn set_glyph(&mut self, glyph: Glyph, width: u16) -> &mut Self {
        self.glyph = glyph;
        self.transparent = false;
        self.occupancy = Occupancy::Lead(width);
        self.link = None;
        self
    }
    pub fn set_char(&mut self, ch: char) -> &mut Self {
        self.set_symbol_width(ch.encode_utf8(&mut [0; 4]), ch.width().unwrap_or(1) as u16)
    }
    pub fn set_fg(&mut self, color: Color) -> &mut Self {
        self.fg = color;
        self
    }
    pub fn set_bg(&mut self, color: Color) -> &mut Self {
        self.bg = color;
        self.solid_background = false;
        self.transparent = false;
        self
    }
    #[inline]
    pub fn set_style(&mut self, style: Style) -> &mut Self {
        if let Some(color) = style.fg {
            self.fg = color;
        }
        if let Some(color) = style.bg {
            self.bg = color;
            self.solid_background &= style.blends_background;
            self.transparent = false;
        }
        if let Some(color) = style.underline_color {
            self.underline_color = color;
            self.pane_color = false;
        }
        if (style.add_modifier | style.sub_modifier).contains(Modifier::UNDERLINED) {
            self.underline = UnderlineStyle::Single;
        }
        self.modifier.insert(style.add_modifier);
        self.modifier.remove(style.sub_modifier);
        self
    }
    pub fn terminal_underline_color(&self) -> Color {
        if self.pane_color {
            Color::Reset
        } else {
            self.underline_color
        }
    }

    // Shared by full logical equality and the terminal's narrower output comparison.
    #[inline(always)]
    fn same_paint_attributes(&self, other: &Self) -> bool {
        self.occupancy == other.occupancy
            && self.fg == other.fg
            && self.bg == other.bg
            && self.modifier == other.modifier
            && self.solid_background == other.solid_background
    }

    // A conservative shortcut for scanning a plain run. The caller must
    // use same_output at the first mismatch, including on styled text.
    #[inline]
    pub fn same_plain_output(&self, other: &Self) -> bool {
        let (Glyph::Ascii(a), Glyph::Ascii(b)) = (&self.glyph, &other.glyph) else {
            return false;
        };
        (a == b)
            & (self.fg == Color::Reset)
            & (other.fg == Color::Reset)
            & (self.bg == Color::Reset)
            & (other.bg == Color::Reset)
            & (self.underline_color == Color::Reset)
            & (other.underline_color == Color::Reset)
            & (self.occupancy == other.occupancy)
            & (self.modifier == other.modifier)
            & (self.underline == other.underline)
            & (self.solid_background == other.solid_background)
    }

    // Reset stays Reset even when the pane owns the underline color.
    #[inline(always)]
    pub fn same_output(&self, other: &Self) -> bool {
        self.same_output_for::<true>(other)
    }

    /// Compare output for a presenter that can distinguish underline shapes
    /// (`true`) or maps every underline to a single line (`false`).
    #[inline(always)]
    pub fn same_output_for<const SHAPES: bool>(&self, other: &Self) -> bool {
        let same_glyph = match (&self.glyph, &other.glyph) {
            (Glyph::Ascii(a), Glyph::Ascii(b)) => a == b,
            _ => self.glyph == other.glyph,
        };
        same_glyph && self.same_output_style::<SHAPES>(other)
    }
    #[inline]
    fn same_output_style<const SHAPES: bool>(&self, other: &Self) -> bool {
        self.same_paint_attributes(other)
            && (!SHAPES
                || !self.modifier.contains(Modifier::UNDERLINED)
                || self.underline == other.underline)
            && ((self.underline_color == Color::Reset && other.underline_color == Color::Reset)
                || self.terminal_underline_color() == other.terminal_underline_color())
    }
}

/// Evidence for skipping row work. Coordinates are relative to the grid.
/// Either a uniform ASCII run or a complete mixed label can be valid.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct RowInfo {
    uniform: Range<u16>,
    // A padded label has a second uniform run from column zero up to the
    // blank suffix. Its bytes and both styles are known, so a fresh paint
    // can reuse the prefix as well as the padding.
    padded: bool,
    // A nonempty label proves that all leads share the first cell's ink,
    // all continuations are clean and the suffix consists of uniform blanks.
    label: String,
    columns: u16,
    // Measured clusters can only be reused as a whole. The byte-to-column
    // arithmetic in label_change is specific to ASCII and CJK letters.
    measured: bool,
}

impl RowInfo {
    fn run(uniform: Range<u16>) -> Self {
        Self {
            uniform,
            ..Self::default()
        }
    }

    // For equal byte and column lengths, a shared byte prefix and suffix
    // also occupy the same columns. Round outwards to complete glyphs.
    // In this alphabet each scalar costs (UTF-8 length + 1) / 2 columns.
    fn label_change(&self, text: &str, columns: usize) -> Option<(Range<usize>, Range<usize>)> {
        if self.measured
            || text.is_empty()
            || self.label.len() != text.len()
            || usize::from(self.columns) != columns
        {
            return None;
        }
        let bytes = changed_bytes(self.label.as_bytes(), text.as_bytes());
        if bytes.is_empty() {
            return Some((0..0, 0..0));
        }
        let start = text.floor_char_boundary(bytes.start);
        let end = text.ceil_char_boundary(bytes.end);
        let width = |s: &str| (s.len() + s.chars().count()) / 2;
        Some((
            start..end,
            width(&text[..start])..columns - width(&text[end..]),
        ))
    }

    /// After an arbitrary edit only the ordinary run may survive.
    fn edit(&mut self) -> &mut Range<u16> {
        self.label.clear();
        self.measured = false;
        self.padded = false;
        &mut self.uniform
    }
}

#[derive(Clone, Debug, Default, Eq)]
/// Owned, row-major grid. Coordinates include the origin of [Buffer::area].
/// Use [Buffer::put] or [Buffer::set_string] for glyph-safe updates.
pub struct Buffer {
    pub(crate) area: Rect,
    content: Vec<Cell>,
    rows: Vec<RowInfo>,
    // Keep these bytes in sync or invalidate the run before mutating cells.
    // Bytes outside tracked runs are stale and must never be compared.
    ascii: Vec<u8>,
    // Allocated only for protocol graphics, never compared as logical cell content.
    graphics: Vec<Vec<Output>>,
}

impl PartialEq for Buffer {
    fn eq(&self, other: &Self) -> bool {
        self.area == other.area && self.content == other.content && self.graphics == other.graphics
    }
}

/// Drop equal 16-byte chunks at either edge of a printable run.
/// Return a conservative range for the remaining writes or comparisons.
pub(crate) fn changed_bytes(old: &[u8], new: &[u8]) -> Range<usize> {
    debug_assert_eq!(old.len(), new.len());
    if old == new {
        return 0..0;
    }
    let first = old
        .as_chunks::<16>()
        .0
        .iter()
        .zip(new.as_chunks::<16>().0)
        .take_while(|(a, b)| a == b)
        .count()
        * 16;
    let last = old[first..]
        .rchunks_exact(16)
        .zip(new[first..].rchunks_exact(16))
        .take_while(|(a, b)| a == b)
        .count()
        * 16;
    first..old.len() - last
}

pub enum AsciiDamage {
    All,
    Inspect(Range<usize>),
}

impl Buffer {
    /// Tracked raw ASCII bytes with uniform attributes, including controls
    /// if supplied through a low-level API. Use [crate::write_ansi] for output.
    pub fn ascii_row(&self, y: u16) -> Option<&[u8]> {
        let row = usize::from(y.checked_sub(self.area.y)?);
        let width = usize::from(self.area.width);
        if self.rows.get(row)?.uniform != (0..self.area.width) {
            return None;
        }
        Some(&self.ascii[row * width..(row + 1) * width])
    }

    /// Compare the styles and exact bytes of the uniform ASCII suffix.
    /// Only skip inspecting prefix cells when both rows have tracked labels.
    #[inline(always)]
    pub fn ascii_damage(&self, other: &Self, row: usize) -> Option<AsciiDamage> {
        self.ascii_damage_for::<true>(other, row)
    }

    #[inline(always)]
    pub(crate) fn ascii_damage_for<const SHAPES: bool>(
        &self,
        other: &Self,
        row: usize,
    ) -> Option<AsciiDamage> {
        if self.area != other.area {
            return None;
        }
        let old_row = self.rows.get(row)?;
        let a = &old_row.uniform;
        let new_row = other.rows.get(row)?;
        let b = &new_row.uniform;
        if a.end != self.area.width || b.end != self.area.width || a.is_empty() || b.is_empty() {
            return None;
        }
        let start = usize::from(a.start.max(b.start));
        let base = row * usize::from(self.area.width);
        let pos = base + start;
        if !self.content[pos].same_output_style::<SHAPES>(&other.content[pos]) {
            return (start == 0).then_some(AsciiDamage::All);
        }
        if old_row.padded && new_row.padded && a.start == b.start {
            let prefix = base..pos;
            return Some(AsciiDamage::Inspect(
                if self.content[base].same_output_style::<SHAPES>(&other.content[base]) {
                    changed_bytes(&self.ascii[prefix.clone()], &other.ascii[prefix])
                } else {
                    0..start
                },
            ));
        }
        let bytes = pos..base + usize::from(self.area.width);
        let old = &self.ascii[bytes.clone()];
        let new = &other.ascii[bytes];
        let changes = changed_bytes(old, new);
        // Test a dense redraw in parallel on the compact bytes. Avoid a
        // second pass over the old cells in the terminal output loop.
        if start == 0
            && changes.len() == old.len()
            && old
                .iter()
                .zip(new)
                .fold(true, |different, (a, b)| different & (a != b))
        {
            return Some(AsciiDamage::All);
        }
        let left = if start == 0 { changes.start } else { 0 };
        Some(AsciiDamage::Inspect(left..start + changes.end))
    }

    /// Full-width ASCII rows, or equally split labels with identical
    /// padding, need only a byte comparison when the ink matches.
    /// A change to a cell through a raw reference invalidates its run.
    #[inline]
    pub(crate) fn comparable_bytes<'a>(
        &'a self,
        other: &'a Self,
        row: usize,
    ) -> Option<(&'a [u8], &'a [u8])> {
        let a = self.rows.get(row)?;
        let b = other.rows.get(row)?;
        let width = self.area.width;
        if a.uniform.end != width || b.uniform != a.uniform || a.uniform.is_empty() {
            return None;
        }
        let start = row * usize::from(width);
        let len = if a.uniform.start == 0 {
            usize::from(width)
        } else {
            let split = usize::from(a.uniform.start);
            if !a.padded || !b.padded || self.content[start + split] != other.content[start + split]
            {
                return None;
            }
            split
        };
        if !self.content[start].same_attributes(&other.content[start]) {
            return None;
        }
        let range = start..start + len;
        Some((&self.ascii[range.clone()], &other.ascii[range]))
    }

    pub(crate) fn label_damage(&self, other: &Self, row: usize) -> Option<Range<usize>> {
        let a = self.rows.get(row)?;
        if a.label.is_empty() {
            return None;
        }
        let b = other.rows.get(row)?;
        if b.measured {
            return None;
        }
        let width = usize::from(self.area.width);
        let start = row * width;
        let last = start + width - 1;
        if !self.content[start].same_attributes(&other.content[start])
            || (usize::from(a.columns) < width && self.content[last] != other.content[last])
        {
            return None;
        }
        Some(a.label_change(&b.label, usize::from(b.columns))?.1)
    }

    /// Matching bytes and one style per run make the intersection either
    /// entirely equal or entirely different. Otherwise compare full cells.
    #[inline]
    pub(crate) fn shared_run(&self, other: &Self, row: usize) -> Range<u16> {
        debug_assert_eq!(self.area, other.area);
        let (Some(a), Some(b)) = (self.rows.get(row), other.rows.get(row)) else {
            return 0..0;
        };
        let shared = a.uniform.start.max(b.uniform.start)..a.uniform.end.min(b.uniform.end);
        if shared.is_empty() {
            return 0..0;
        }
        let base = row * usize::from(self.area.width);
        let bytes = base + usize::from(shared.start)..base + usize::from(shared.end);
        if self.ascii[bytes.clone()] == other.ascii[bytes] {
            shared
        } else {
            0..0
        }
    }

    /// Keep a known run in a neighboring pane when the write misses it.
    fn invalidate_columns(&mut self, x: u16, y: u16, width: u16) {
        if let Some(run) = self
            .rows
            .get_mut(usize::from(y - self.area.y))
            .map(RowInfo::edit)
        {
            let left = x - self.area.x;
            if left < run.end && left + width > run.start {
                *run = 0..0;
            }
        }
    }

    /// Fresh paints can reuse tracked cells in recycled storage. A raw
    /// mutation clears the runs, so restart tracking after such a paint.
    pub(crate) fn track_uniform_rows(&mut self) {
        self.rows
            .resize(usize::from(self.area.height), RowInfo::default());
        self.ascii.resize(self.content.len(), b' ');
    }

    #[inline]
    pub fn as_slice(&self) -> &[Cell] {
        &self.content
    }

    /// Borrow all cells in row order. Normalize after changing glyph widths.
    pub fn as_mut_slice(&mut self) -> &mut [Cell] {
        self.rows.clear();
        &mut self.content
    }

    /// The origin and dimensions of this grid. Use [Buffer::resize] to replace them.
    #[inline]
    pub fn area(&self) -> Rect {
        self.area
    }

    /// Move this grid without changing its cells, row tracking or output.
    /// Clamp the origin so the exclusive right and bottom edges still fit.
    pub fn set_origin(&mut self, pos: Position) {
        self.area.x = pos.x.min(u16::MAX - self.area.width);
        self.area.y = pos.y.min(u16::MAX - self.area.height);
    }

    /// Allocate a blank grid. Bound dimensions before passing untrusted geometry.
    pub fn empty(area: Rect) -> Self {
        let mut buf = Self::default();
        buf.resize(area);
        buf
    }
    pub fn reset(&mut self) {
        self.reset_graphics();
        if !self.rows.is_empty() {
            self.rows.fill(RowInfo::run(0..self.area.width));
            self.ascii.fill(b' ');
        }
        self.content.fill_with(Cell::default);
    }

    pub fn reset_graphics(&mut self) {
        for row in &mut self.graphics {
            row.clear();
        }
    }

    /// Initialize the remaining full rows except the interior that a
    /// bordered frame is about to replace. Fill across row boundaries.
    pub(crate) fn fill_outside(&mut self, first: u16, interior: Rect, style: Style) {
        if interior.is_empty() && !self.rows.is_empty() {
            for y in first..self.area.bottom() {
                if !self.reuse_ascii_row(y, "", style, Style::default()) {
                    self.paint_blanks(Rect::new(self.area.x, y, self.area.width, 1), style, false);
                }
            }
            return;
        }
        // Most viewport fills set just the background. Keep the other
        // channels constant across the hot loop, as in reset_outside.
        if style.fg.is_none() && style.underline_color.is_none() && style.add_modifier.is_empty() {
            let bg = style.bg.unwrap_or(Color::Reset);
            self.fill_remaining(first, interior, || Cell { bg, ..Cell::EMPTY });
        } else {
            self.fill_remaining(first, interior, || Cell::styled_ascii(b' ', style));
        }
    }

    pub(crate) fn reset_outside(&mut self, interior: Rect) {
        self.reset_graphics();
        self.fill_remaining(self.area.y, interior, Cell::default);
    }

    fn fill_remaining(&mut self, first: u16, interior: Rect, blank: impl Fn() -> Cell) {
        if let Some(tail) = self.rows.get_mut(usize::from(first - self.area.y)..) {
            tail.fill(RowInfo::default());
        }
        let mut start = self.index_of(self.area.x, first);
        for y in first.max(interior.y)..interior.bottom() {
            let end = self.index_of(interior.x, y);
            self.content[start..end].fill_with(&blank);
            start = end + usize::from(interior.width);
        }
        self.content[start..].fill_with(blank);
    }

    /// Discard the current contents and initialize a blank grid. Dimensions
    /// are clipped so that exclusive bounds fit in the coordinate space.
    pub fn resize(&mut self, mut area: Rect) {
        area.width = area.right() - area.x;
        area.height = area.bottom() - area.y;
        self.area = area;
        self.graphics.clear();
        self.rows.clear();
        self.content.clear();
        self.content.resize_with(
            usize::from(area.width) * usize::from(area.height),
            Cell::default,
        );
        self.rows.resize(
            usize::from(self.area.height),
            RowInfo::run(0..self.area.width),
        );
        self.ascii.clear();
        self.ascii.resize(self.content.len(), b' ');
    }
    #[inline]
    pub fn index_of(&self, x: u16, y: u16) -> usize {
        usize::from(y - self.area.y) * usize::from(self.area.width) + usize::from(x - self.area.x)
    }
    #[inline]
    pub fn cell(&self, point: impl Into<Position>) -> Option<&Cell> {
        let p = point.into();
        self.area.contains(p).then(|| &self[p])
    }
    #[inline]
    pub fn cell_mut(&mut self, point: impl Into<Position>) -> Option<&mut Cell> {
        let p = point.into();
        self.area.contains(p).then(|| &mut self[p])
    }
    #[inline]
    pub fn set_style(&mut self, area: Rect, style: Style) {
        let area = self.area.intersection(area);
        if area.is_empty() || style == Style::default() {
            return;
        }
        for y in area.y..area.bottom() {
            self.invalidate_columns(area.x, y, area.width);
            let start = self.index_of(area.x, y);
            for cell in &mut self.content[start..start + usize::from(area.width)] {
                cell.set_style(style);
            }
        }
    }

    /// Erase the entire old glyph when either edge of a write lands inside it.
    #[inline]
    fn clear_crossing(&mut self, x: u16, y: u16) {
        let offset = self[(x, y)].offset();
        if offset == 0 {
            return;
        }
        let start = x.saturating_sub(offset).max(self.area.x);
        let end = start
            .saturating_add(self[(start, y)].width())
            .min(self.area.right());
        // A direct edit can narrow the lead before normalization repairs
        // the old continuation. Keep the replacement if it ends before x.
        if x >= end {
            return;
        }
        for col in start..end {
            self[(col, y)].set_symbol(" ");
        }
    }

    pub fn put(&mut self, x: u16, y: u16, symbol: &str, width: u16, style: Style) {
        if width == 0 || !self.area.contains((x, y).into()) || width > self.area.right() - x {
            return;
        }
        self.clear_crossing(x, y);
        if x + width < self.area.right() {
            self.clear_crossing(x + width, y);
        }
        // A wide grapheme is one edit. Invalidate once and initialize the
        // contiguous cells without looking up row metadata for every column.
        self.invalidate_columns(x, y, width);
        let start = self.index_of(x, y);
        let cells = &mut self.content[start..start + usize::from(width)];
        cells[0].set_symbol_width(symbol, width).set_style(style);
        for (i, cell) in cells[1..].iter_mut().enumerate() {
            *cell = Cell {
                occupancy: Occupancy::Continuation(i as u16 + 1),
                ..Cell::EMPTY
            };
        }
    }

    pub fn repeat_symbol(
        &mut self,
        positions: impl Iterator<Item = (u16, u16)>,
        symbol: &str,
        fg: Option<Color>,
    ) {
        let width = glyph_width(symbol).max(1);
        if width > 1 {
            let style = Style {
                fg,
                ..Style::default()
            };
            for (x, y) in positions {
                self.put(x, y, symbol, width, style);
            }
            return;
        }
        let glyph = Glyph::new(symbol);
        for pos @ (x, y) in positions {
            // A border can cross an existing glyph on either side. Keep the
            // precomputed symbol on the common single-column path.
            if self[pos].width() != 1 {
                self.clear_crossing(x, y);
                if x + 1 < self.area.right() {
                    self.clear_crossing(x + 1, y);
                }
            }
            let cell = self[pos].set_glyph(glyph.clone(), width);
            if let Some(color) = fg {
                cell.fg = color;
            }
        }
    }

    /// One printable byte per cell, already limited to the right edge.
    fn write_ascii(&mut self, x: u16, y: u16, bytes: &[u8], style: Style) {
        let right = x + bytes.len() as u16;
        let left = self.area.x.max(x);
        if left >= right || !(self.area.y..self.area.bottom()).contains(&y) {
            return;
        }

        let start = self.index_of(left, y);
        let visible = &bytes[usize::from(left - x)..];
        // An unstyled write replaces only the glyph in an existing run.
        // On mixed rows keep the full cell update, including occupancy,
        // transparency and links.
        if style == Style::default()
            && let Some(run) = self
                .rows
                .get_mut(usize::from(y - self.area.y))
                .map(RowInfo::edit)
            && left - self.area.x >= run.start
            && right - self.area.x <= run.end
        {
            let old = &mut self.ascii[start..start + visible.len()];
            let changed = changed_bytes(old, visible);
            if !changed.is_empty() {
                old[changed.clone()].copy_from_slice(&visible[changed.clone()]);
                // Fixed groups let the compiler unroll dense glyph writes.
                // Keep the short tail for sparse edits and arbitrary widths.
                let (cells, tail) =
                    self.content[start + changed.start..start + changed.end].as_chunks_mut::<8>();
                let (bytes, rest) = visible[changed].as_chunks::<8>();
                for (group, data) in cells.iter_mut().zip(bytes) {
                    for i in 0..8 {
                        group[i].glyph = Glyph::Ascii(data[i]);
                    }
                }
                for (cell, &byte) in tail.iter_mut().zip(rest) {
                    cell.glyph = Glyph::Ascii(byte);
                }
            }
            return;
        }
        // A tracked ASCII run contains no wide glyphs. Only other runs
        // can split a glyph at either edge of a contiguous overwrite.
        self.clear_crossing(left, y);
        if right < self.area.right() {
            self.clear_crossing(right, y);
        }
        self.invalidate_columns(left, y, visible.len() as u16);
        let cells = &mut self.content[start..start + visible.len()];
        if style == Style::default() {
            for (cell, &byte) in cells.iter_mut().zip(visible) {
                cell.set_glyph(Glyph::Ascii(byte), 1);
            }
        } else {
            for (cell, &byte) in cells.iter_mut().zip(visible) {
                cell.set_glyph(Glyph::Ascii(byte), 1).set_style(style);
            }
        }
    }

    /// Adjacent CJK letters have independent two-column cells. Keep the final
    /// base for grapheme segmentation if an unclassified character follows it,
    /// even beyond the clip (combining marks, variation selectors, Hangul).
    fn write_cjk(&mut self, x: u16, y: u16, text: &str, limit: u16, style: Style) -> u16 {
        let mut count = 0u16;
        for ch in text.chars().take(usize::from(limit / 2) + 1) {
            if !is_cjk_letter(ch) {
                break;
            }
            count += 1;
        }
        let tail = &text[usize::from(count) * 3..];
        if tail.as_bytes().first().is_some_and(|b| !b.is_ascii()) {
            count = count.saturating_sub(1);
        }
        count = count.min(limit / 2);
        if count == 0 {
            return 0;
        }
        let width = count * 2;
        self.invalidate_columns(x, y, width);
        self.clear_crossing(x, y);
        let mut start = self.index_of(x, y);
        let letters = text.as_bytes().as_chunks::<3>().0;
        let mut edge = x;
        let right = self.area.right();
        let patch = style != Style::default();
        for &bytes in &letters[..usize::from(count)] {
            edge += 2;
            // Keep the same edge-repair order as individual puts. Direct
            // glyph edits can leave stale continuations until normalization.
            if edge < right && self.content[start + 2].offset() != 0 {
                self.clear_crossing(edge, y);
            }
            let [lead, continuation] = self.content[start..]
                .first_chunk_mut()
                .expect("clipped CJK letter must fit both columns");
            lead.set_glyph(Glyph::Cjk(bytes), 2);
            if patch {
                lead.set_style(style);
            }
            *continuation = Cell {
                occupancy: Occupancy::Continuation(1),
                ..Cell::EMPTY
            };
            start += 2;
        }
        count
    }

    /// Write one run, clipping to the right edge.
    /// Panics if an ASCII run contains non-ASCII bytes.
    #[inline]
    pub fn put_run(&mut self, x: u16, y: u16, run: TextRun<'_>, style: Style) {
        match run {
            TextRun::Ascii(bytes) => {
                let limit = usize::from(self.area.right().saturating_sub(x)).min(bytes.len());
                let bytes = &bytes[..limit];
                assert!(bytes.is_ascii(), "expected ASCII run");
                self.write_ascii(x, y, bytes, style)
            }
            TextRun::Cluster(symbol, width) => self.put(x, y, symbol, width, style),
        }
    }

    /// Draw whole grapheme clusters up to the column limit and the right edge.
    /// Return the next column and the original row. This operation never wraps.
    #[inline]
    pub fn set_stringn(
        &mut self,
        x: u16,
        y: u16,
        text: impl AsRef<str>,
        limit: usize,
        style: Style,
    ) -> (u16, u16) {
        let end = self
            .area
            .right()
            .min(x.saturating_add(u16::try_from(limit).unwrap_or(u16::MAX)));
        let text = text.as_ref();
        let bytes = text.as_bytes();
        // Only scan a whole span if it fits. The non-short-circuit reduction
        // lets the compiler check printable bytes in parallel.
        if bytes.len() <= usize::from(end.saturating_sub(x))
            && bytes
                .iter()
                .fold(true, |ok, b| ok & matches!(b, b' '..=b'~'))
        {
            self.write_ascii(x, y, bytes, style);
            return (x + bytes.len() as u16, y);
        }
        (self.write_graphemes(x, y, text, end, style).0, y)
    }

    // Return the next column and whether the entire input fit. A wide
    // cluster can exhaust the iterator even though it failed to fit.
    #[inline]
    fn write_graphemes(
        &mut self,
        mut x: u16,
        y: u16,
        text: &str,
        end: u16,
        style: Style,
    ) -> (u16, bool) {
        let mut text = text.graphemes(true);
        while x < end {
            let rest = text.as_str();
            if rest.as_bytes().first().is_some_and(|b| !b.is_ascii())
                && self.area.contains((x, y).into())
            {
                let count = self.write_cjk(x, y, rest, end - x, style);
                if count != 0 {
                    text = rest[usize::from(count) * 3..].graphemes(true);
                    x += count * 2;
                    continue;
                }
            }
            let Some(run) = TextRun::next(&mut text, end - x) else {
                break;
            };
            let width = run.width();
            if width > end - x {
                return (x, false);
            }
            self.put_run(x, y, run, style);
            x += width;
        }
        (x, text.as_str().is_empty())
    }
    pub fn set_span(&mut self, x: u16, y: u16, span: &Span<'_>, limit: u16) -> (u16, u16) {
        self.set_stringn(x, y, &span.content, usize::from(limit), span.style)
    }
    pub fn set_line(&mut self, mut x: u16, y: u16, line: &Line<'_>, limit: u16) -> (u16, u16) {
        let end = x.saturating_add(limit);
        for span in &line.spans {
            (x, _) = self.set_stringn(
                x,
                y,
                &span.content,
                usize::from(end - x),
                line.style.patch(span.style),
            );
            if x == end {
                break;
            }
        }
        (x, y)
    }
    /// Paint text on one line, stopping before a glyph that would cross the edge.
    #[inline]
    pub fn set_string(&mut self, x: u16, y: u16, text: &str, style: Style) -> (u16, u16) {
        self.set_stringn(x, y, text, usize::MAX, style)
    }
    pub fn with_lines<const N: usize>(lines: [&str; N]) -> Self {
        let width = lines
            .iter()
            .map(|line| line.width())
            .max()
            .unwrap_or_default()
            .min(usize::from(u16::MAX)) as u16;
        let mut buf = Self::empty(Rect::new(
            0,
            0,
            width,
            u16::try_from(N).expect("too many rows"),
        ));
        for (y, line) in lines.into_iter().enumerate() {
            buf.set_string(0, y as u16, line, Style::default());
        }
        buf
    }

    /// Finalize rows after direct cell edits or compositing. A clipped lead is never sent as a
    /// wrapping character. A continuation whose lead was erased becomes an ordinary blank.
    #[inline]
    pub fn normalize(&mut self, area: Rect) {
        let area = self.area.intersection(area);
        if area.is_empty() {
            return;
        }
        let left = usize::from(area.x - self.area.x);
        let right = usize::from(area.right() - self.area.x);
        for y in area.y..area.bottom() {
            let begin = self.index_of(self.area.x, y);
            let row = &mut self.content[begin..begin + usize::from(self.area.width)];
            let mut x = 0;
            let tracked = self.rows.get_mut(usize::from(y - self.area.y));
            if tracked
                .as_ref()
                .is_some_and(|row| row.padded || !row.label.is_empty())
            {
                continue;
            }
            let mut run = tracked.map(|row| &mut row.uniform);
            if let Some(run) = run.as_deref_mut()
                && !Range::is_empty(run)
                && usize::from(run.start) < right
            {
                // A custom glyph edit left of the run can consume its first
                // columns. Resume beyond both the glyph and the ASCII run.
                x = Self::normalize_until(row, 0, left, usize::from(run.start));
                run.start = run.end.min(x as u16);
                x = x.max(usize::from(run.end));
            }
            // A partial normalization can still turn cells just beyond
            // the right edge into continuations of a newly widened glyph.
            let reach = Self::normalize_until(row, x, left, right);
            if reach > right
                && let Some(run) = run
                && usize::from(run.start) >= right
                && usize::from(run.start) < reach
            {
                *run = 0..0;
            }
        }
    }

    fn normalize_until(row: &mut [Cell], mut x: usize, left: usize, right: usize) -> usize {
        while x < right {
            let width = usize::from(row[x].width());
            if width == 1 {
                x += 1;
                continue;
            }
            if width == 0 || x + width > row.len() {
                if x >= left {
                    row[x].set_symbol(" ");
                }
                x += 1;
                continue;
            }
            if x + width > left {
                for (i, cell) in row[x + 1..x + width].iter_mut().enumerate() {
                    if cell.glyph != Glyph::SPACE {
                        cell.set_symbol(" ");
                    }
                    cell.occupancy = Occupancy::Continuation((i + 1) as u16);
                }
            }
            x += width;
        }
        x
    }

    /// Rows without protocol instructions keep an empty slice, even in a mixed frame.
    #[inline]
    pub fn output_row(&self, y: u16) -> &[Output] {
        self.graphics
            .get(usize::from(y - self.area.y))
            .map_or(&[], Vec::as_slice)
    }

    #[inline]
    pub fn output(&self, x: u16, y: u16) -> &Output {
        self.output_row(y)
            .get(usize::from(x - self.area.x))
            .unwrap_or(&Output::Normal)
    }

    /// The terminal uses the encoded anchor in place of its logical content.
    #[inline]
    pub fn output_cell(&self, x: u16, y: u16) -> &Cell {
        #[cfg(feature = "graphics")]
        if let Output::Command(cell) = self.output(x, y) {
            return cell;
        }
        &self[(x, y)]
    }

    /// A later layer can cover an image or append another placement at this anchor.
    /// Keep the original text until the paint resolves the surviving commands.
    #[cfg(feature = "graphics")]
    pub fn stage_graphic(&mut self, x: u16, y: u16, command: Arc<String>, keeps_text: bool) {
        let index = self.index_of(x, y);
        if !matches!(self.output(x, y), Output::Underlay(_)) {
            let underlay = if keeps_text {
                self.content[index].clone()
            } else {
                Cell::EMPTY
            };
            self.set_output(x, y, Output::Underlay(Box::new(underlay)));
        }
        self.invalidate_columns(x, y, 1);
        let cell = &mut self.content[index];
        let width = if keeps_text { cell.width().max(1) } else { 1 };
        cell.set_glyph(Glyph::Command(command), width);
    }

    /// Move surviving terminal commands out of the logical grid before damage comparison.
    #[cfg(feature = "graphics")]
    pub fn finish_graphics(&mut self) {
        let width = usize::from(self.area.width);
        if !self.graphics.is_empty() {
            self.rows.clear();
        }
        for (i, row) in self.graphics.iter_mut().enumerate() {
            if row.is_empty() {
                continue;
            }
            for (cell, action) in self.content[i * width..].iter_mut().zip(row) {
                if !matches!(action, Output::Underlay(_)) {
                    continue;
                }
                if let Output::Underlay(mut underlay) = std::mem::take(action)
                    && matches!(cell.glyph, Glyph::Command(_))
                {
                    std::mem::swap(cell, &mut underlay);
                    *action = Output::Command(underlay);
                }
            }
        }
    }

    pub fn discard_output(&mut self) {
        self.graphics = Vec::new();
    }

    fn ensure_output_row(&mut self, y: u16) -> &mut [Output] {
        if self.graphics.is_empty() {
            self.graphics
                .resize_with(usize::from(self.area.height), Vec::new);
        }
        let row = &mut self.graphics[usize::from(y - self.area.y)];
        if row.is_empty() {
            row.resize(usize::from(self.area.width), Output::Normal);
        }
        row
    }

    pub fn set_output(&mut self, x: u16, y: u16, action: Output) {
        if action == Output::Normal && self.output_row(y).is_empty() {
            return;
        }
        let column = usize::from(x - self.area.x);
        self.ensure_output_row(y)[column] = action;
    }

    fn clear_output(&mut self, x: u16, y: u16, width: usize) {
        let Some(row) = self.graphics.get_mut(usize::from(y - self.area.y)) else {
            return;
        };
        if row.is_empty() {
            return;
        }
        if width == row.len() {
            row.clear();
        } else {
            let start = usize::from(x - self.area.x);
            row[start..start + width].fill(Output::Normal);
        }
    }

    /// Copy a logical paint, reusing this grid's allocation. Protocol commands
    /// belong only to the physical terminal that emitted them.
    pub fn clone_cells_from(&mut self, src: &Self) {
        self.area = src.area;
        self.rows.clear();
        self.content.clone_from(&src.content);
        self.discard_output();
    }

    /// Copy an aligned patch, including any graphics instructions that cover its cells.
    pub fn copy_from(&mut self, src: &Self, area: Rect) {
        let area = self.area.intersection(src.area).intersection(area);
        if area.is_empty() {
            return;
        }
        let width = usize::from(area.width);
        for y in area.y..area.bottom() {
            let from = src.index_of(area.x, y);
            let to = self.index_of(area.x, y);
            // Preserve row metadata across full-width patches. A shared
            // suffix already has the source bytes and a uniform style,
            // so one cell comparison proves whether it needs copying.
            let row = usize::from(y - self.area.y);
            let mut cells = width;
            if self.area == src.area
                && area.width == self.area.width
                && row < self.rows.len()
                && row < src.rows.len()
            {
                let shared = self.shared_run(src, row);
                if shared.end == area.width {
                    let pos = to + usize::from(shared.start);
                    if self.content[pos] == src.content[pos] {
                        cells = usize::from(shared.start);
                    }
                }
                self.rows[row].clone_from(&src.rows[row]);
                self.ascii[to..to + cells].copy_from_slice(&src.ascii[from..from + cells]);
            } else {
                self.invalidate_columns(area.x, y, area.width);
            }
            self.content[to..to + cells].clone_from_slice(&src.content[from..from + cells]);
            let actions = src.output_row(y);
            if actions.is_empty() {
                self.clear_output(area.x, y, width);
            } else {
                let from = usize::from(area.x - src.area.x);
                let to = usize::from(area.x - self.area.x);
                self.ensure_output_row(y)[to..to + width]
                    .clone_from_slice(&actions[from..from + width]);
            }
        }
    }

    pub fn clear(&mut self, rect: Rect) {
        self.clear_styled(rect, Style::default());
    }

    /// Erase crossing glyphs and graphics just like a clear, applying the
    /// replacement style in the same pass instead of revisiting every cell.
    pub fn clear_styled(&mut self, rect: Rect, style: Style) {
        self.paint_blanks(rect, style, true);
    }

    /// Break glyphs at either edge before a clipped row loses its offsets.
    #[inline]
    pub fn clear_crossing_glyphs(&mut self, rect: Rect, y: u16) {
        self.clear_crossing(rect.x, y);
        if rect.right() < self.area.right() {
            self.clear_crossing(rect.right(), y);
        }
    }

    fn clear_row_edges(&mut self, rect: Rect, y: u16) {
        self.clear_crossing_glyphs(rect, y);
        self.clear_output(rect.x, y, usize::from(rect.width));
    }

    // Validate the entire label before committing a fast-path write. A
    // following combining mark can extend even the last visible base.
    pub(crate) fn try_replace_label<const CLIP: bool>(
        &mut self,
        area: Rect,
        text: &str,
        base: Style,
        ink: Style,
    ) -> bool {
        let row = usize::from(area.y - self.area.y);
        let width = usize::from(self.area.width);
        let start = row * width;
        let style = base.patch(ink);
        let old = self.rows.get(row).filter(|old| {
            if old.label.is_empty() || old.columns > area.width || (old.measured && !CLIP) {
                return false;
            }
            let mut first = Cell::styled_ascii(b' ', style);
            first.occupancy = self.content[start].occupancy;
            self.content[start].same_attributes(&first)
                && (usize::from(old.columns) == width
                    || self.content[start + width - 1]
                        .same_attributes(&Cell::styled_ascii(b' ', base)))
        });
        if old.is_some_and(|old| old.label == text) {
            self.clear_output(area.x, area.y, width);
            return true;
        }
        let mut available = usize::from(area.width);
        for ch in text.chars() {
            match ch {
                ' '..='~' if available > 0 => available -= 1,
                _ if available >= 2 && is_cjk_letter(ch) => available -= 2,
                _ if CLIP => {
                    self.replace_graphemes(area, text, base, ink);
                    return true;
                }
                _ => return false,
            }
        }
        let columns = usize::from(area.width) - available;
        let change = old.and_then(|old| old.label_change(text, columns));
        self.clear_output(area.x, area.y, width);
        if let Some(info) = self.rows.get_mut(row) {
            *info.edit() = 0..0;
            info.label.push_str(text);
            info.columns = columns as u16;
        }
        let cells = &mut self.content[start..start + width];
        let (mut bytes, mut label) = if let Some((bytes, range)) = change {
            (&text.as_bytes()[bytes], &mut cells[range])
        } else {
            let (label, tail) = cells.split_at_mut(columns);
            tail.fill_with(|| Cell::styled_ascii(b' ', base));
            (text.as_bytes(), label)
        };
        label.fill_with(|| Cell::styled_ascii(b' ', style));
        while let Some((&first, rest)) = bytes.split_first() {
            if first.is_ascii() {
                label[0].glyph = Glyph::Ascii(first);
                label = &mut label[1..];
                bytes = rest;
            } else {
                label[0].glyph = Glyph::Cjk([first, rest[0], rest[1]]);
                label[0].occupancy = Occupancy::Lead(2);
                label[1] = Cell {
                    occupancy: Occupancy::Continuation(1),
                    ..Cell::EMPTY
                };
                label = &mut label[2..];
                bytes = &rest[2..];
            }
        }
        true
    }

    fn replace_graphemes(&mut self, area: Rect, text: &str, base: Style, ink: Style) {
        let row = Rect::new(area.x, area.y, self.area.width, 1);
        self.clear_output(row.x, row.y, row.width.into());
        self.paint_blanks(row, base, false);
        let (end, complete) = self.write_graphemes(row.x, row.y, text, area.right(), ink);
        // A grapheme can contain arbitrarily many combining marks. Bound
        // the additional copy by the grid size and never cache a clipped prefix.
        if complete
            && end > row.x
            && text.len() <= 4 * usize::from(row.width)
            && let Some(info) = self.rows.get_mut(usize::from(row.y - self.area.y))
        {
            *info.edit() = 0..0;
            // A small change in UTF-8 length need not double a long row.
            info.label.reserve_exact(text.len());
            info.label.push_str(text);
            info.columns = end - row.x;
            info.measured = true;
        }
    }

    /// Reuse a blank suffix and any matching label on a recycled row.
    pub(crate) fn reuse_ascii_row(&mut self, y: u16, text: &str, base: Style, ink: Style) -> bool {
        let row = usize::from(y - self.area.y);
        let Some(tracked) = self.rows.get_mut(row) else {
            return false;
        };
        let width = usize::from(self.area.width);
        let run = &tracked.uniform;
        let split = usize::from(run.start);
        if run.end != self.area.width || split >= width || text.len() > width {
            return false;
        }
        let start = row * width;
        let bytes = &mut self.ascii[start..start + width];
        let resolved = base.patch(ink);
        // Full rows have no padding. Compare against resolved ink, even
        // when the pending background differs from the text style.
        if split == 0 && text.len() == width {
            let target = Cell::styled_ascii(b' ', resolved);
            if !self.content[start].same_attributes(&target) {
                if bytes != text.as_bytes() {
                    return false;
                }
                // A tracked row consists solely of unlinked opaque ASCII.
                // Restyle it without replacing or dropping the glyphs.
                for cell in &mut self.content[start..start + width] {
                    cell.fg = target.fg;
                    cell.bg = target.bg;
                    cell.modifier = target.modifier;
                    cell.underline_color = target.underline_color;
                }
                self.clear_output(self.area.x, y, width);
                return true;
            }
            let changed = changed_bytes(bytes, text.as_bytes());
            if !changed.is_empty() {
                let source = &text.as_bytes()[changed.clone()];
                bytes[changed.clone()].copy_from_slice(source);
                for (cell, &byte) in self.content[start + changed.start..start + changed.end]
                    .iter_mut()
                    .zip(source)
                {
                    cell.glyph = Glyph::Ascii(byte);
                }
            }
            self.clear_output(self.area.x, y, width);
            return true;
        }
        if !self.content[start + split].same_attributes(&Cell::styled_ascii(b' ', base))
            || (!tracked.padded
                && !bytes[text.len().max(split)..]
                    .iter()
                    .fold(true, |ok, &b| ok & (b == b' ')))
        {
            return false;
        }
        if split == 0 && (text.is_empty() || resolved == base) && bytes.starts_with(text.as_bytes())
        {
            self.clear_output(self.area.x, y, width);
            return true;
        }
        if split != text.len() {
            return false;
        }
        if tracked.padded
            && bytes.starts_with(text.as_bytes())
            && self.content[start].same_attributes(&Cell::styled_ascii(b' ', resolved))
        {
            self.clear_output(self.area.x, y, width);
            return true;
        }
        bytes[..split].copy_from_slice(text.as_bytes());
        tracked.padded = split > 0;
        self.clear_output(self.area.x, y, width);
        for (cell, &byte) in self.content[start..start + split]
            .iter_mut()
            .zip(text.as_bytes())
        {
            *cell = Cell::styled_ascii(byte, resolved);
        }
        true
    }

    /// Clear a clipped row and write printable ASCII over it in a single pass.
    /// Every column gets a fresh cell, even when the source ends mid-row.
    /// Panics for invalid rectangles or non-ASCII spans. For arbitrary text
    /// use [Buffer::set_string] instead.
    pub fn replace_ascii_row<'a>(
        &mut self,
        area: Rect,
        base: Style,
        spans: impl IntoIterator<Item = Span<'a>>,
    ) {
        if area.is_empty() {
            return;
        }
        assert_eq!(area.height, 1);
        assert_eq!(area.intersection(self.area), area);
        self.invalidate_columns(area.x, area.y, area.width);
        self.clear_row_edges(area, area.y);
        let start = self.index_of(area.x, area.y);
        let mut tail = &mut self.content[start..start + usize::from(area.width)];
        let mut tracked = self
            .rows
            .get_mut(usize::from(area.y - self.area.y))
            .map(RowInfo::edit);
        let mut extend_with_padding = false;
        let mut x = area.x - self.area.x;
        let row = start - usize::from(x);
        for span in spans {
            let bytes = span.content.as_bytes();
            assert!(bytes.is_ascii(), "expected ASCII span");
            let (run, rest) = tail.split_at_mut(bytes.len().min(tail.len()));
            let style = base.patch(span.style);
            for (cell, &byte) in run.iter_mut().zip(bytes) {
                *cell = Cell::styled_ascii(byte, style);
            }
            let end = x + run.len() as u16;
            if let Some(longest) = tracked.as_deref_mut()
                && !run.is_empty()
            {
                extend_with_padding = run.len() > longest.len() && style == base;
                if run.len() > longest.len() {
                    *longest = x..end;
                    self.ascii[row + usize::from(x)..row + usize::from(end)]
                        .copy_from_slice(&bytes[..run.len()]);
                }
            }
            x = end;
            tail = rest;
            if tail.is_empty() {
                break;
            }
        }
        tail.fill_with(|| Cell::styled_ascii(b' ', base));
        if let Some(longest) = tracked
            && !tail.is_empty()
            && (extend_with_padding || tail.len() >= longest.len())
        {
            let end = x + tail.len() as u16;
            self.ascii[row + usize::from(x)..row + usize::from(end)].fill(b' ');
            if !extend_with_padding {
                longest.start = x;
            }
            longest.end = end;
        }
    }

    pub(crate) fn paint_blanks(&mut self, rect: Rect, style: Style, clear: bool) {
        let rect = rect.intersection(self.area);
        if rect.is_empty() {
            return;
        }
        for y in rect.y..rect.bottom() {
            if clear {
                self.clear_row_edges(rect, y);
            }
            let start = self.index_of(rect.x, y);
            if let Some(run) = self
                .rows
                .get_mut(usize::from(y - self.area.y))
                .map(RowInfo::edit)
            {
                let left = rect.x - self.area.x;
                let right = left + rect.width;
                if rect.width >= run.end - run.start || (left < run.end && right > run.start) {
                    *run = left..right;
                    self.ascii[start..start + usize::from(rect.width)].fill(b' ');
                }
            }
            let range = start..start + usize::from(rect.width);
            self.content[range].fill_with(|| Cell::styled_ascii(b' ', style));
        }
    }

    /// Move complete rows and discard output instructions on the exposed rows.
    pub fn scroll(&mut self, rows: &std::ops::Range<u16>, delta: i16, fill: &Cell) {
        let area = self.area;
        if rows.start >= rows.end || rows.start < area.y || rows.end > area.bottom() || delta == 0 {
            return;
        }
        let width = usize::from(area.width);
        let start = usize::from(rows.start - area.y);
        let end = usize::from(rows.end - area.y);
        let count = usize::from(delta.unsigned_abs()).min(end - start);
        let left = if delta > 0 {
            count
        } else {
            end - start - count
        };
        let exposed = if delta > 0 {
            end - count..end
        } else {
            start..start + count
        };
        self.rows.clear();
        self.content[start * width..end * width].rotate_left(left * width);
        self.content[exposed.start * width..exposed.end * width].fill(fill.clone());
        if !self.graphics.is_empty() {
            self.graphics[start..end].rotate_left(left);
            for row in &mut self.graphics[exposed] {
                row.clear();
            }
        }
    }
}

impl<P: Into<Position>> Index<P> for Buffer {
    type Output = Cell;
    #[inline]
    fn index(&self, point: P) -> &Cell {
        let p = point.into();
        assert!(self.area.contains(p), "cell outside grid");
        &self.content[self.index_of(p.x, p.y)]
    }
}
impl<P: Into<Position>> IndexMut<P> for Buffer {
    #[inline]
    fn index_mut(&mut self, point: P) -> &mut Cell {
        let p = point.into();
        assert!(self.area.contains(p), "cell outside grid");
        let index = self.index_of(p.x, p.y);
        self.invalidate_columns(p.x, p.y, 1);
        &mut self.content[index]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_labels_reuse_long_glyphs_without_caching_unbounded_input() {
        let area = Rect::new(0, 0, 16, 1);
        let mut grid = Buffer::empty(area);
        let mut paint = |text: &str| {
            let mut frame = crate::Frame::fresh(&mut grid);
            frame.write_label_clipped(area, text, Style::new());
            let grid = frame.buffer_mut();
            let Glyph::Long(glyph) = &grid[(0, 0)].glyph else {
                panic!("expected a long cluster");
            };
            (Arc::clone(glyph), grid.rows[0].label.len())
        };
        let (first, _) = paint("🧑🏽‍🚀");
        let (next, _) = paint("🧑🏽‍🚀");
        assert!(Arc::ptr_eq(&first, &next));
        let long = format!("e{}", "\u{301}".repeat(64));
        let (glyph, cached) = paint(&long);
        assert_eq!(*glyph, long);
        assert_eq!(cached, 0);
    }

    #[test]
    fn clipped_text_replaces_crossing_glyphs_and_keeps_combining_marks() {
        let mut buf = Buffer::empty(Rect::new(5, 2, 7, 1));
        let style = Style::default().bg(Color::Blue);
        buf.put(5, 2, "界", 2, style);
        buf.put(9, 2, "👩🏽‍💻", 3, style);
        buf.set_stringn(6, 2, "fade", 4, Style::default());
        let row: String = buf.content.iter().map(Cell::symbol).collect();
        assert_eq!(row, " fade  ");
        assert!(buf.content.iter().all(|cell| cell.width() == 1));
        assert_eq!(buf[(9, 2)].bg, Color::Blue);

        buf.set_stringn(6, 2, "xe\u{301}y", 2, Style::default());
        assert_eq!(buf[(7, 2)].symbol(), "e\u{301}");
        assert_eq!(buf[(8, 2)].symbol(), "d");

        // The clipped final kana still owns its combining mark. A run
        // starting on a continuation must also erase the old lead.
        buf.put(5, 2, "界", 2, style);
        buf.set_stringn(6, 2, "海語か\u{3099}未", 6, Style::default());
        assert_eq!(buf[(5, 2)].symbol(), " ");
        for (x, expected) in [(6, "海"), (8, "語"), (10, "か\u{3099}")] {
            assert_eq!(buf[(x, 2)].symbol(), expected);
            assert_eq!(buf[(x, 2)].width(), 2);
            assert_eq!(buf[(x + 1, 2)].offset(), 1);
        }

        // A border can replace a lead before its neighbor is drawn.
        buf.put(5, 2, "界", 2, style);
        buf[(5, 2)].set_char('A');
        buf.put(6, 2, "B", 1, style);
        assert_eq!(buf[(5, 2)].symbol(), "A");

        // A clipped effect can widen a lead into a neighboring blank run,
        // then narrow it before a label writes over the continuation.
        buf.clear(Rect::new(6, 2, 6, 1));
        buf[(5, 2)].set_char('界');
        buf.normalize(Rect::new(5, 2, 1, 1));
        buf[(5, 2)].set_char('A');
        buf.set_stringn(6, 2, "B", 1, Style::default());
        assert_eq!(buf[(6, 2)], Cell::new("B"));
    }

    #[test]
    fn styled_clear_erases_crossing_glyphs_and_only_the_covered_graphics() {
        let mut buf = Buffer::with_lines(["界abc界"]);
        buf.set_output(2, 0, Output::Skip);
        buf.set_output(6, 0, Output::Skip);
        let style = Style::default()
            .bg(Color::Blue)
            .fg(Color::White)
            .underline_color(Color::Red)
            .add_modifier(Modifier::UNDERLINED | Modifier::BOLD);
        let before = buf.clone();
        buf.clear_styled(Rect::new(1, 0, 5, 1), style);

        let mut expected = Cell::EMPTY;
        expected.set_style(style);
        assert!(buf.content[1..6].iter().all(|cell| *cell == expected));
        assert_eq!(buf[(0, 0)], Cell::EMPTY);
        assert_eq!(buf[(6, 0)], Cell::EMPTY);
        assert_eq!(buf.output(2, 0), &Output::Normal);
        assert_eq!(buf.output(6, 0), &Output::Skip);

        // A terminal can supply a shorter row during resize. The uncovered
        // tail and both crossing glyphs must match a separate clear and write.
        for text in ["", "xy", "more than fits"] {
            let spans = [
                Span::styled(text, Style::default().remove_modifier(Modifier::BOLD)),
                Span::styled("!", Style::default().fg(Color::Green)),
            ];
            let mut actual = before.clone();
            actual.replace_ascii_row(Rect::new(1, 0, 5, 1), style, spans.clone());
            let mut reference = buf.clone();
            reference.set_line(1, 0, &Line::from(spans.to_vec()), 5);
            assert_eq!(actual, reference);
        }
    }

    #[test]
    fn recycled_labels_replace_stale_text_style_and_padding() {
        use crate::Frame;
        let area = Rect::new(3, 5, 39, 2);
        let mut scratch = Buffer::empty(area);
        let ink = Style::default().fg(Color::Green);
        let bg = Style::default().bg(Color::Blue);
        for (text, style, base) in [
            ("longer text", ink, bg),
            ("new content", ink.add_modifier(Modifier::BOLD), bg),
            ("new content", ink, Style::default()),
            ("short", Style::default(), Style::default()),
            ("short", Style::default(), Style::default()),
            ("", ink, bg),
        ] {
            let mut frame = Frame::fresh(&mut scratch);
            frame.fill_blank(area, base);
            frame.write_ascii(area.x, area.y, text, style);
            let mut expected = Buffer::empty(area);
            expected.set_style(area, base);
            expected.set_stringn(area.x, area.y, text, usize::from(area.width), style);
            assert_eq!(frame.buffer_mut().as_slice(), expected.as_slice());
            // A stale row below the next label must also be cleared.
            scratch[(4, 6)].set_char('!');
        }
    }

    #[test]
    fn overwriting_any_column_removes_the_entire_previous_glyph() {
        let mut buf = Buffer::empty(Rect::new(5, 2, 20, 1));
        let mut model = [(" ", 1u16); 20];
        // Exercise writes into either edge of a cluster and right-edge clipping. The PTY may
        // supply a width unrelated to Unicode's, including for a long emoji sequence.
        for n in 0..250 {
            let at = (n * 13 + n / 5) % model.len();
            let (symbol, width) =
                [("👩🏽‍💻", 2), ("x", 1), ("界", 2), ("a", 4), ("e\u{301}", 1)][n % 5];
            buf.put(5 + at as u16, 2, symbol, width, Style::default());
            let end = at + usize::from(width);
            if end <= model.len() {
                let mut start = 0;
                while start < model.len() {
                    let next = start + usize::from(model[start].1);
                    if start < end && next > at {
                        model[start..next].fill((" ", 1));
                    }
                    start = next;
                }
                model[at] = (symbol, width);
                model[at + 1..end].fill((" ", 0));
            }
            for (cell, expected) in buf.content.iter().zip(model) {
                assert_eq!((cell.symbol(), cell.width()), expected, "write {n}");
            }
        }
    }
}
