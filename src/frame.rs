//! A single paint pass, shared by all presentation targets.

use super::buffer::{Buffer, TextRun};
use super::layout::{Position, Rect};
use super::style::Style;
use super::text::Span;

/// An operation that paints into a rectangle of the destination.
pub trait Widget {
    /// Paint only the supplied region.
    fn render(self, area: Rect, buf: &mut Buffer);
}

/// One painting pass. Call [Frame::buffer_mut] before presenting a fresh
/// frame to materialize any remaining deferred background fills.
pub struct Frame<'a> {
    buffer: &'a mut Buffer,
    cursor: Option<Position>,
    background: Background,
    current: Rect,
}

enum Background {
    PendingReset,
    // A full opaque fill on fresh storage. Rows before first are initialized.
    PendingRows { first: u16, style: Style },
    PendingInterior(Rect, Style),
    Blank(Rect, Style),
    Painted,
}

impl<'a> Frame<'a> {
    /// Start a pass that preserves existing contents until overwritten.
    #[inline]
    pub fn new(buffer: &'a mut Buffer) -> Self {
        Self {
            current: buffer.area,
            buffer,
            cursor: None,
            background: Background::Painted,
        }
    }

    /// Begin a full repaint of recycled storage. A first opaque fill can
    /// initialize the cells itself. Finish through `buffer_mut` even for an
    /// empty tree so the reset takes effect before presenting the buffer.
    #[inline]
    pub fn fresh(buffer: &'a mut Buffer) -> Self {
        buffer.track_uniform_rows();
        Self {
            background: Background::PendingReset,
            ..Self::new(buffer)
        }
    }

    #[inline]
    pub fn area(&self) -> Rect {
        self.buffer.area
    }

    /// Begin repainting `area` of recycled storage in the viewport style.
    /// The cells around it keep stale content from earlier paints.
    #[inline]
    pub fn begin_region(&mut self, area: Rect, style: Style) {
        if matches!(
            self.background,
            Background::PendingRows { .. } | Background::PendingInterior(..)
        ) {
            self.buffer_mut();
        }
        // Whole rows have no crossing glyphs. Let the first opaque label
        // supply the row and its padding just as on a full repaint.
        if area.width == self.area().width
            && !area.is_empty()
            && area.intersection(self.area()) == area
            && (area.y..area.bottom()).all(|y| self.buffer.output_row(y).is_empty())
        {
            self.buffer.track_uniform_rows();
            self.background = Background::PendingRows {
                first: area.y,
                style,
            };
        } else {
            self.fill_blank(area, style);
        }
        self.current = area;
    }

    /// The cells that hold this pass's content. Painters that inspect
    /// neighbors must treat everything outside it as blank.
    #[inline]
    pub fn current_area(&self) -> Rect {
        self.current
    }

    /// Finish deferred clears and return the grid for inspection or direct edits.
    #[inline]
    pub fn buffer_mut(&mut self) -> &mut Buffer {
        match self.background {
            Background::PendingReset => self.buffer.reset(),
            Background::PendingRows { first, style } => {
                if self.current == self.area() {
                    self.buffer.fill_outside(first, Rect::default(), style);
                } else {
                    self.buffer_for_rows(self.current);
                }
            }
            Background::PendingInterior(area, style) => {
                self.buffer.paint_blanks(area, style, false)
            }
            _ => {}
        }
        self.background = Background::Painted;
        self.buffer
    }

    /// On a fresh frame, initialize cells directly in the screen style.
    /// A seeded frame still needs to preserve existing glyphs and attributes.
    #[inline]
    pub fn set_screen_background(&mut self, style: Style) {
        let area = self.area();
        if matches!(self.background, Background::PendingReset) {
            self.fill_blank(area, style);
        } else {
            self.buffer_mut().set_style(area, style);
        }
    }

    /// For painters confined to the rows of `area`. Materialize a prefix
    /// so that headers can paint before a pane covers the rows below them.
    #[inline]
    pub fn buffer_for_rows(&mut self, area: Rect) -> &mut Buffer {
        let Background::PendingRows { first, style } = self.background else {
            return self.buffer_mut();
        };
        let bounds = self.area();
        let end = area.bottom().min(self.current.bottom());
        if end > first {
            let rows = Rect::new(bounds.x, first, bounds.width, end - first);
            self.buffer.paint_blanks(rows, style, false);
            self.advance_rows(end, style);
        }
        self.buffer
    }

    fn advance_rows(&mut self, first: u16, style: Style) {
        self.background = if first == self.current.bottom() {
            Background::Painted
        } else {
            Background::PendingRows { first, style }
        };
    }

    /// Try to paint a complete, left-aligned label on the next fresh row.
    ///
    /// The label must fit in `area` without clipping. Currently accepts
    /// printable ASCII and independent two-column CJK letters. On success
    /// the rest of the row has the pending background. On failure nothing
    /// changes and the caller can apply wrapping, ellipsis or other layout.
    #[must_use]
    pub fn try_write_label(&mut self, area: Rect, text: &str, style: Style) -> bool {
        self.write_fresh_label::<false>(area, text, style)
    }

    /// Paint one line at the top left of `area`, clipping at whole graphemes.
    /// Empty areas do nothing. On an untouched fresh row, the remaining cells
    /// get the pending background. On a seeded row, [Buffer::set_stringn]
    /// preserves surrounding content except for glyphs crossing the write.
    ///
    /// For the next untouched row starting at the grid's left edge, a complete
    /// label can reuse its measured glyphs across paints. Use [Self::try_write_label]
    /// instead if the caller needs to choose a layout when the label does not fit.
    ///
    /// ```
    /// use lipan_render::{Buffer, Frame, Rect, Style};
    ///
    /// let mut grid = Buffer::empty(Rect::new(0, 0, 8, 1));
    /// for width in [3, 3, 2] {
    ///     let mut frame = Frame::fresh(&mut grid);
    ///     frame.write_label_clipped(Rect::new(0, 0, width, 1), "a👩‍💻", Style::new());
    ///     let row = frame.buffer_mut();
    ///     assert_eq!(row[(1, 0)].symbol(), if width == 3 { "👩‍💻" } else { " " });
    /// }
    /// ```
    pub fn write_label_clipped(&mut self, area: Rect, text: &str, style: Style) {
        if area.is_empty() || self.write_fresh_label::<true>(area, text, style) {
            return;
        }
        self.buffer_for_rows(Rect::new(area.x, area.y, area.width, 1))
            .set_stringn(area.x, area.y, text, area.width.into(), style);
    }

    fn write_fresh_label<const CLIP: bool>(
        &mut self,
        area: Rect,
        text: &str,
        style: Style,
    ) -> bool {
        let bounds = self.area();
        if area.is_empty()
            || area.x != bounds.x
            || area.width > bounds.width
            || area.y >= self.current.bottom()
        {
            return false;
        }
        let base = match self.background {
            Background::PendingReset if area.y == bounds.y => Style::default(),
            Background::PendingRows { first, style } if area.y == first => style,
            _ => return false,
        };
        if !self
            .buffer
            .try_replace_label::<CLIP>(area, text, base, style)
        {
            return false;
        }
        if matches!(self.background, Background::PendingReset) {
            self.buffer.reset_graphics();
        }
        self.advance_rows(area.y + 1, base);
        true
    }

    /// A left-aligned label can initialize the next untouched row in one
    /// pass. The tail still gets the pending background, even outside the label.
    /// Non-ASCII text is painted through the regular grapheme-aware path.
    #[inline]
    pub fn write_ascii(&mut self, x: u16, y: u16, text: &str, style: Style) {
        let bounds = self.area();
        if !text.is_ascii() {
            self.buffer_for_rows(Rect::new(x, y, bounds.width, 1))
                .set_string(x, y, text, style);
            return;
        }
        if x == bounds.x && y < bounds.bottom() {
            let base = match self.background {
                Background::PendingReset if y == bounds.y => {
                    self.buffer.reset_graphics();
                    Some(Style::default())
                }
                Background::PendingRows { first, style } if y == first => Some(style),
                _ => None,
            };
            if let Some(base) = base {
                let row = Rect::new(x, y, bounds.width, 1);
                if !self.buffer.reuse_ascii_row(y, text, base, style) {
                    self.buffer
                        .replace_ascii_row(row, base, [Span::styled(text, style)]);
                }
                self.advance_rows(y + 1, base);
                return;
            }
        }
        self.buffer_for_rows(Rect::new(x, y, text.len() as u16, 1))
            .put_run(x, y, TextRun::Ascii(text.as_bytes()), style);
    }

    /// Draw only the border ring. The caller must treat the interior as
    /// blank when looking at neighbors until the next buffer access.
    #[inline]
    pub fn border_buffer(&mut self, area: Rect, style: Style) -> &mut Buffer {
        debug_assert_eq!(area.intersection(self.area()), area);
        match self.background {
            Background::PendingReset => self.buffer.reset_outside(area),
            Background::PendingRows { first, style } if self.current == self.area() => {
                self.buffer.fill_outside(first, area, style)
            }
            _ => {
                self.buffer_mut();
            }
        }
        self.background = Background::PendingInterior(area, style);
        self.buffer
    }

    /// Only a writer replacing the whole interior may discard the fill.
    /// Crossing-glyph cleanup reads both edges before writing. Materialize
    /// first if a stale continuation could make it clear the wrong cells.
    #[inline]
    pub fn replacing(&mut self, area: Rect) -> &mut Buffer {
        if let Background::PendingInterior(pending, _) = self.background
            && area == pending
            && (area.y..area.bottom()).all(|y| {
                self.buffer[(area.x, y)].offset() == 0
                    && (area.right() == self.area().right()
                        || self.buffer[(area.right(), y)].offset() == 0)
            })
        {
            self.background = Background::Painted;
            return self.buffer;
        }
        self.buffer_mut()
    }

    /// Nested containers can request the same opaque fill. Only reuse cells
    /// painted in this pass, with the entire resolved style unchanged.
    #[inline]
    pub fn fill_blank(&mut self, area: Rect, style: Style) {
        if let Background::Blank(outer, previous) = self.background
            && previous == style
            && outer.intersection(area) == area
        {
            #[cfg(debug_assertions)]
            {
                let mut expected = super::buffer::Cell::EMPTY;
                expected.set_style(style);
                debug_assert!(area.positions().all(|pos| self.buffer[pos] == expected));
            }
            return;
        }
        if matches!(self.background, Background::PendingReset) && area == self.area() {
            self.buffer.reset_graphics();
            self.background = Background::PendingRows {
                first: area.y,
                style,
            };
            return;
        }
        if let Background::PendingRows {
            first,
            style: pending,
        } = self.background
        {
            if first <= area.y && pending == style {
                return;
            }
            self.buffer_for_rows(area).clear_styled(area, style);
            return;
        }
        self.replacing(area).clear_styled(area, style);
        self.background = Background::Blank(area, style);
    }

    #[inline]
    pub fn cursor_position(&self) -> Option<Position> {
        self.cursor
    }

    #[inline]
    pub fn set_cursor_position(&mut self, position: impl Into<Position>) {
        self.cursor = Some(position.into());
    }

    #[inline]
    pub fn render_widget(&mut self, widget: impl Widget, area: Rect) {
        widget.render(area, self.buffer_for_rows(area));
    }
}
