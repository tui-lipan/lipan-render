//! Deterministic differential checks for reader-visible cell and damage semantics.
#![forbid(unsafe_code)]

use std::sync::Arc;

use lipan_render::{
    Buffer, Cell, Frame, Hyperlink, Modifier, Position, Rect, Span, Style, TerminalColor as Color,
    UnderlineStyle, write_ansi,
};
use lipan_vt::Terminal;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

// Keep the exact stream independent of the host and the test runner.
struct XorShift32(u32);

impl XorShift32 {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.next() as usize % values.len()]
    }
}

// Scan every column without relying on the renderer's row metadata. Extend
// damage over both the glyph being erased and its replacement.
fn check_damage(previous: &Buffer, current: &Buffer, frame: usize) {
    let area = current.area();
    for y in area.y..area.bottom() {
        let mut start = area.right();
        let mut end = area.x;
        for x in area.x..area.right() {
            if current[(x, y)] != previous[(x, y)] {
                for grid in [previous, current] {
                    let lead = x - grid[(x, y)].offset();
                    start = start.min(lead);
                    end = end.max(lead + grid[(lead, y)].width());
                }
            }
        }
        let expected = (start < end).then_some(start..end);
        assert_eq!(
            current.row_damage(previous, y),
            expected,
            "frame {frame}, row {y}, {area:?}"
        );
    }
}

#[test]
fn clipped_text_matches_grapheme_writes() {
    // Include isolated combining marks, emoji modifiers, Hangul, regional
    // indicators, C0 and C1 controls, and bases just before a clip boundary.
    const PARTS: &[&str] = &[
        "A", "é", "a", "b", "\u{301}", "🇵", "🇱", "🛰", "⌚", "\u{200d}", "\u{fe0e}", "\u{fe0f}",
        "\r", "\n", "🎓", "男", "ぁ", "ab", "🇹", "가", "ㄱ", "ᄀ", "ᆽ", "🍉", "🏻", "界", "好",
        "\0", "a", "0", "\u{20e3}", "\u{903}", "\u{d4e}", "\u{1b}", "\u{9b}",
    ];
    let mut random = XorShift32(93_817_654);
    let area = Rect::new(1, 1, 29, 1);
    let mut actual = Buffer::empty(area);
    let mut expected = actual.clone();
    for step in 0..250_000 {
        let x = (random.next() % 32) as u16;
        let limit = (random.next() % 30) as u16;
        let style = random.pick(&[Style::new(), Style::new().fg(Color::Blue)]);
        let text: String = (0..1 + random.next() % 30)
            .map(|_| random.pick(PARTS))
            .collect();
        let (end, _) = actual.set_stringn(x, area.y, &text, usize::from(limit), style);
        let mut column = x;
        for glyph in text.graphemes(true) {
            if glyph.chars().any(char::is_control) {
                continue;
            }
            let width = glyph.width() as u16;
            if width == 0 {
                continue;
            }
            if column + width > area.right().min(x + limit) {
                break;
            }
            expected.put(column, area.y, glyph, width, style);
            column += width;
        }
        assert_eq!(end, column, "step {step}, x={x}, limit={limit}, {text:?}");
        if actual != expected {
            for pos in area.positions() {
                assert_eq!(
                    actual[pos], expected[pos],
                    "step {step}, {pos:?}, x={x}, limit={limit}, {text:?}"
                );
            }
            panic!("unexpected geometry or output difference at step {step}");
        }
    }
}

#[test]
fn moving_recycled_rows_match_fresh_paints() {
    let mut random = XorShift32(779_111);
    let colors = [
        Color::Reset,
        Color::Green,
        Color::Rgb(3, 255, 1),
        Color::Indexed(254),
    ];
    for width in [
        1, 2, 3, 7, 9, 10, 16, 17, 31, 32, 33, 63, 64, 65, 129, 160, 511,
    ] {
        let mut previous = Buffer::empty(Rect::new(0, 0, width, 4));
        let mut scratch = previous.clone();
        for step in 0..4_000 {
            let origin = Position::new(random.next() as u16, random.next() as u16);
            scratch.set_origin(origin);
            previous.set_origin(origin);
            let area = scratch.area();
            let base = Style::new().bg(random.pick(&colors));
            let mut paint = Frame::fresh(&mut scratch);
            paint.set_screen_background(base);
            let mut reference = Buffer::empty(area);
            reference.set_style(area, base);
            for y in area.y..area.bottom() {
                let style = Style::new()
                    .fg(random.pick(&colors))
                    .add_modifier(Modifier::from_bits_truncate(random.next() as u16));
                let len = match step % 37 {
                    0..=13 => width,
                    14..=24 => width / 2,
                    25..=30 => width / 3,
                    _ => random.next() as u16 % width,
                };
                let mut label = if step % 3 == 0 { "a" } else { "b" }.repeat(usize::from(len));
                if len > 0 && random.next().is_multiple_of(5) {
                    label.replace_range(0..1, "*");
                }
                if len >= 2 && (step + usize::from(y)) % 5 < 2 {
                    let at = random.next() as usize % (usize::from(len) - 1);
                    label.replace_range(at..at + 2, random.pick(&["京", "海", "か", "가"]));
                    assert!(paint.try_write_label(Rect::new(area.x, y, width, 1), &label, style));
                    reference.set_string(area.x, y, &label, style);
                    continue;
                }
                if step % 11 < 3 {
                    let text = ["e\u{301}👩‍💻", "🇵🇱", "か\u{3099}❤️", "a\t界"][step / 11 % 4];
                    let limit = if step % 11 == 0 { len.max(1) } else { width };
                    paint.write_label_clipped(Rect::new(area.x, y, limit, 1), text, style);
                    reference.set_stringn(area.x, y, text, limit.into(), style);
                    continue;
                }
                paint.write_ascii(area.x, y, &label, style);
                for (offset, ch) in label.chars().enumerate() {
                    reference[(area.x + offset as u16, y)]
                        .set_char(ch)
                        .set_style(style);
                }
            }
            let grid = paint.buffer_mut();
            if grid.as_slice() != reference.as_slice() {
                let pos = area.positions().find(|&p| grid[p] != reference[p]).unwrap();
                assert_eq!(grid[pos], reference[pos], "step {step}, {area:?}, {pos:?}");
            }
            // Disturb the recycled storage, including metadata absent from
            // plain text, before it becomes the next presentation reference.
            for y in area.y..area.bottom() {
                let x = area.x + random.next() as u16 % width;
                let suffix = Rect::new(x, y, area.right() - x, 1);
                match random.next() % 13 {
                    0 => grid[(x, y)].transparent = true,
                    1 => grid[(x, y)].pane_color = true,
                    2 => grid[(x, y)].underline = UnderlineStyle::Dotted,
                    3 => grid[(x, y)].link = Some(Arc::new(Hyperlink::new(123, "uri".into()))),
                    4 => {
                        grid[(x, y)].set_char('界');
                    }
                    5 => {
                        grid.set_string(x, y, "a東b", base);
                    }
                    6 => grid.copy_from(&previous, Rect::new(area.x, y, width, 1)),
                    7 => grid.copy_from(&previous, suffix),
                    8 => grid.repeat_symbol([(x, y)].into_iter(), "界", None),
                    9 => grid.clear(suffix),
                    _ => {}
                }
            }
            grid.normalize(area);
            check_damage(&previous, grid, step);
            if random.next().is_multiple_of(11) {
                grid.scroll(&(area.y..area.bottom()), 1, &Cell::EMPTY);
            }
            std::mem::swap(&mut previous, &mut scratch);
        }
    }
}

fn edit(grid: &mut Buffer, previous: &Buffer, random: &mut XorShift32) {
    let area = grid.area();
    let x = (random.next() % u32::from(area.width)) as u16;
    let y = random.next() as u16 % area.height;
    let len = 1 + random.next() as u16 % (area.width - x);
    let colors = [
        Color::Reset,
        Color::Red,
        Color::White,
        Color::Indexed(254),
        Color::Rgb(255, 154, 61),
        Color::Rgb(
            random.next() as u8,
            random.next() as u8,
            random.next() as u8,
        ),
    ];
    let modifiers = Modifier::from_bits_truncate(random.next() as u16)
        - (Modifier::SLOW_BLINK | Modifier::RAPID_BLINK);
    let style = if random.next().is_multiple_of(3) {
        Style::new()
    } else {
        Style::new()
            .fg(random.pick(&colors))
            .bg(random.pick(&colors))
            .add_modifier(modifiers)
            .underline_color(random.pick(&colors))
    };
    let patch = Rect::new(x, y, len, 1);
    match random.next() % 13 {
        0 => grid[(x, y)].set_char('t').underline = UnderlineStyle::Curly,
        1 => {
            grid.set_string(x, y, "a界東京e\u{301}!c.", style);
        }
        2 => grid.clear_styled(patch, style),
        3 => grid.scroll(&(y..area.height), random.pick(&[-1, 1]), &Cell::EMPTY),
        4 => grid.copy_from(previous, Rect::new(0, y, area.width, 1)),
        5 => grid.set_style(patch, style),
        6 => {
            grid.set_string(x, y, "wxyz", style);
        }
        7 => grid.replace_ascii_row(patch, style, [Span::raw("AB"), Span::styled("fg", style)]),
        8 => grid.put(x, y, "醒", 2, style),
        9 => grid[(x, y)].link = Some(Arc::new(Hyperlink::new(3, "uri".into()))),
        10 => {
            if random.next().is_multiple_of(6) {
                grid.reset();
            }
        }
        which => {
            let mut frame = Frame::fresh(grid);
            frame.set_screen_background(style);
            let width = if which == 11 { area.width } else { len };
            let text = "a".repeat(usize::from(width));
            for row in 0..area.height {
                frame.write_ascii(0, row, &text, Style::new().fg(Color::Blue));
            }
            frame.buffer_mut();
        }
    }
}

fn visible(
    cell: &lipan_vt::Cell,
) -> (
    char,
    &[char],
    lipan_vt::CellAttrs,
    lipan_vt::CellColor,
    lipan_vt::CellColor,
    Option<lipan_vt::CellColor>,
) {
    (
        cell.character(),
        cell.combining(),
        cell.attributes(),
        cell.foreground(),
        cell.background(),
        cell.underline(),
    )
}

#[test]
fn incremental_ansi_matches_fresh_output() {
    for seed in 1..=50 {
        let mut random = XorShift32(seed);
        let area = Rect::new(0, 0, (seed % 50) as u16 + 1, 4);
        let mut scratch = Buffer::empty(area);
        let mut previous = scratch.clone();
        let mut incremental = Terminal::new(area.height, area.width, 0);
        let mut fresh = Terminal::new(area.height, area.width, 0);
        let mut bytes = Vec::new();
        for step in 0..2_500 {
            for _ in 0..1 + random.next() % 5 {
                edit(&mut scratch, &previous, &mut random);
            }
            scratch.normalize(area);
            check_damage(&previous, &scratch, step);
            for y in 0..area.height {
                if let Some(run) = scratch.ascii_row(y) {
                    let mut expected = scratch[(0, y)].clone();
                    for (x, &byte) in run.iter().enumerate() {
                        expected.set_char(char::from(byte));
                        assert_eq!(
                            scratch[(x as u16, y)],
                            expected,
                            "cached bytes, seed {seed}, step {step}, x={x}, y={y}"
                        );
                    }
                }
            }
            bytes.clear();
            write_ansi(&mut bytes, &scratch, Some(&previous)).unwrap();
            for chunk in bytes.chunks(1 + random.next() as usize % 23) {
                incremental.feed(chunk);
            }
            bytes.clear();
            write_ansi(&mut bytes, &scratch, None).unwrap();
            fresh.reset();
            fresh.feed(&bytes);
            for y in 0..fresh.rows() {
                let actual = incremental.row(y).unwrap();
                let expected = fresh.row(y).unwrap();
                for (x, (a, b)) in actual.cells().iter().zip(expected.cells()).enumerate() {
                    assert_eq!(
                        visible(a),
                        visible(b),
                        "seed {seed}, step {step}, x={x}, y={y}"
                    );
                }
            }
            std::mem::swap(&mut previous, &mut scratch);
        }
    }
}
