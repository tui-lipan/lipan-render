//! Logical differences between painted grids. Cursor, protocol graphics and
//! presentation acknowledgements belong to the host.
use crate::{Buffer, Cell};
use std::ops::Range;

impl Buffer {
    /// Smallest interval covering the logical edits and the full glyphs
    /// intersected at either edge. Coordinates are absolute, including the origin.
    /// A geometry change invalidates every row of the new area. The caller
    /// is responsible for clearing exposed parts of the old area.
    #[inline]
    pub fn row_damage(&self, previous: &Self, row: u16) -> Option<Range<u16>> {
        let area = self.area();
        if area.is_empty() || !(area.y..area.bottom()).contains(&row) {
            return None;
        }
        if area != previous.area() {
            return Some(area.x..area.right());
        }
        let width = usize::from(area.width);
        let index = usize::from(row - area.y);
        let cells = index * width..(index + 1) * width;
        let old = &previous.as_slice()[cells.clone()];
        let new = &self.as_slice()[cells];
        let changed = if let Some((a, b)) = previous.comparable_bytes(self, index) {
            let bounds = crate::buffer::changed_bytes(a, b);
            let mut pairs = a[bounds.clone()].iter().zip(&b[bounds.clone()]);
            pairs.position(|(x, y)| x != y).map(|first| {
                let last = first + 1 + pairs.rposition(|(x, y)| x != y).map_or(0, |i| i + 1);
                (bounds.start + first) as u16..(bounds.start + last) as u16
            })
        } else if let Some(range) = previous.label_damage(self, index) {
            let start = range.start as u16;
            changed_columns(&old[range.clone()], &new[range])
                .map(|r| start + r.start..start + r.end)
        } else {
            changed_around_run(old, new, previous.shared_run(self, index))
        };
        debug_assert_eq!(changed, changed_columns(old, new), "damage on row {row}");
        let changed = changed?;
        let before = whole_glyphs(old, changed.clone());
        let after = whole_glyphs(new, changed);
        Some(area.x + before.start.min(after.start)..area.x + before.end.max(after.end))
    }
}

/// A shared run is either entirely equal or
/// entirely changed. Scan only the edges that can extend the damage.
fn changed_around_run(old: &[Cell], new: &[Cell], run: Range<u16>) -> Option<Range<u16>> {
    if run.is_empty() {
        return changed_columns(old, new);
    }
    let start = usize::from(run.start);
    let end = usize::from(run.end);
    debug_assert!(
        old[start..end]
            .iter()
            .zip(&new[start..end])
            .all(|(a, b)| (a == b) == (old[start] == new[start]))
    );
    let mut left = old[..start].iter().zip(&new[..start]);
    let mut right = old[end..].iter().zip(&new[end..]);
    let first = left.position(|(a, b)| a != b);
    let last = right.rposition(|(a, b)| a != b).map(|i| end + i + 1);
    if first.is_some() && last.is_some() || old[start] != new[start] {
        return Some(first.unwrap_or(start) as u16..last.unwrap_or(end) as u16);
    }
    // A change on just one side can end before the run or start after it.
    if let Some(first) = first {
        let width = left.rposition(|(a, b)| a != b).map_or(1, |i| i + 2);
        return Some(first as u16..(first + width) as u16);
    }
    last.map(|last| {
        let offset = right.position(|(a, b)| a != b).unwrap_or(last - 1 - end);
        (end + offset) as u16..last as u16
    })
}

/// Compare two equal-length rows of at most 65,535 cells. Returns relative
/// columns before widening for the glyphs touched by the edit.
pub fn changed_columns(old: &[Cell], new: &[Cell]) -> Option<Range<u16>> {
    let mut pairs = old.iter().zip(new);
    let start = pairs.position(|(a, b)| a != b)?;
    // Search only the remaining suffix. Unchanged rows are scanned once.
    let end = start + 1 + pairs.rposition(|(a, b)| a != b).map_or(0, |i| i + 1);
    Some(start as u16..end as u16)
}

/// Expand a nonempty interval within a normalized row to include the
/// complete glyph at each edge. Both endpoints must lie in the row bounds.
pub fn whole_glyphs(row: &[Cell], mut columns: Range<u16>) -> Range<u16> {
    let start = usize::from(columns.start);
    let last = usize::from(columns.end - 1);
    columns.start = columns.start.saturating_sub(row[start].offset());
    let lead = last.saturating_sub(usize::from(row[last].offset()));
    let reach = lead + usize::from(row[lead].width());
    columns.end = columns.end.max(reach.min(row.len()) as u16);
    columns
}
