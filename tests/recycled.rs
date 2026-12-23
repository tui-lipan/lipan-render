use lipan_render::{
    Buffer, Cell, Frame, Hyperlink, Modifier, Rect, Style, TerminalColor as Color, UnderlineStyle,
    write_ansi,
};
use std::sync::Arc;

#[test]
fn recycled_rows_match_fresh_paints_and_complete_damage() {
    // The paint target is two frames old. Damage is relative to the most
    // recently presented frame. Neither comparison may assume they coincide.
    for width in [1u16, 15, 16, 17, 47, 80, 160] {
        let area = Rect::new(4, 3, width, 3);
        let mut current = Buffer::empty(area);
        let mut scratch = current.clone();
        let mut rng = 2654435761u32;
        for generation in 0..256 {
            let mut reference = Buffer::empty(area);
            let mut frame = Frame::fresh(&mut scratch);
            let base = Style::new().bg(if generation % 11 < 9 {
                Color::Blue
            } else {
                Color::Reset
            });
            frame.set_screen_background(base);
            reference.set_style(area, base);
            for y in area.y..area.bottom() {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let n = usize::from(match generation % 32 {
                    0..=9 => width,
                    10..=18 => width / 2,
                    19..=24 => width / 3,
                    _ => (rng as u16) % width,
                });
                let mut text = "a".repeat(n);
                if n > 0 {
                    let i = rng as usize % n;
                    text.replace_range(i..i + 1, if generation % 3 == 0 { "b" } else { " " });
                }
                let ink = if generation % 17 < 14 {
                    Style::new().fg(Color::Green)
                } else {
                    Style::new().add_modifier(Modifier::BOLD)
                };
                frame.write_ascii(area.x, y, &text, ink);
                for (offset, byte) in text.bytes().enumerate() {
                    let cell = &mut reference[(area.x + offset as u16, y)];
                    cell.set_char(char::from(byte)).set_style(ink);
                }
            }
            let target = frame.buffer_mut();
            if generation % 7 == 0 {
                for buffer in [&mut *target, &mut reference] {
                    let cell = &mut buffer[(area.x + width / 2, 4)];
                    cell.link = Some(Arc::new(Hyperlink::new(5, "target".into())));
                    cell.transparent = true;
                    cell.pane_color = true;
                    cell.underline = UnderlineStyle::Curly;
                }
            }
            if generation % 13 == 0 {
                for buffer in [&mut *target, &mut reference] {
                    buffer.put(area.x, 3, "界", 2, Style::new());
                }
            }
            assert_eq!(target.as_slice(), reference.as_slice());
            for y in area.y..area.bottom() {
                let mut diff =
                    (area.x..area.right()).filter(|&x| current[(x, y)] != reference[(x, y)]);
                let expected = diff.next().map(|x| x..diff.next_back().unwrap_or(x) + 1);
                assert_eq!(target.row_damage(&current, y), expected);
            }
            std::mem::swap(&mut current, &mut scratch);
        }
    }
}

#[test]
fn clipped_edges_and_link_only_changes() {
    let area = Rect::new(u16::MAX - 4, u16::MAX - 1, 12, 8);
    let mut b = Buffer::empty(area);
    assert_eq!(b.area(), Rect::new(area.x, area.y, 4, 1));
    let before = b.clone();
    b.set_string(area.x, area.y, "ab界c", Style::new());
    assert_eq!(b.row_damage(&before, area.y), Some(area.x..u16::MAX));
    let before = b.clone();
    b[(area.x + 2, area.y)].link = Some(Arc::new(Hyperlink::new(1, "a".into())));
    assert_eq!(b.row_damage(&before, area.y), Some(area.x + 2..u16::MAX));
    assert_eq!(b.row_damage(&before, u16::MAX), None);
    let mut frame = Frame::fresh(&mut b);
    frame.write_ascii(area.x, area.y, "abcd", Style::new());
    assert_eq!(frame.buffer_mut()[(area.x + 2, area.y)], Cell::new("c"));
}

#[test]
fn moving_grid_preserves_rows_and_consecutive_regions_clear_their_own_contents() {
    let mut buffer = Buffer::with_lines(["abc", "xyz"]);
    buffer.set_origin((3, 4).into());
    assert_eq!(buffer.ascii_row(3), None);
    assert_eq!(buffer[(3, 5)].symbol(), "x");
    let mut frame = Frame::new(&mut buffer);
    frame.begin_region(Rect::new(3, 4, 3, 1), Style::new().bg(Color::Blue));
    frame.begin_region(Rect::new(3, 5, 3, 1), Style::new().bg(Color::Red));
    let result = frame.buffer_mut();
    for x in 3..6 {
        assert_eq!(result[(x, 4)].symbol(), " ");
        assert_eq!(result[(x, 4)].bg, Color::Blue);
        assert_eq!(result[(x, 5)].bg, Color::Red);
    }
    result.repeat_symbol([(3, 4), (5, 5)].into_iter(), "界", None);
    assert_eq!(result[(4, 4)].offset(), 1);
    assert_eq!(result[(5, 5)].symbol(), " ");
}

#[test]
#[should_panic(expected = "cell outside grid")]
fn writing_past_right_edge_cannot_alias_the_next_row() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 3, 2));
    buf[(3, 0)].set_char('Z');
}

#[test]
fn rejected_labels_leave_the_row_available_for_layout() {
    let area = Rect::new(4, 3, 10, 2);
    let mut grid = Buffer::empty(area);
    let mut frame = Frame::fresh(&mut grid);
    let ink = Style::new().fg(Color::Green);
    for text in [
        "a界\u{301}",
        "aか\u{3099}",
        "각\u{11a8}",
        "a界\u{fe0f}",
        "a👩‍💻",
        "a\t",
        "a\nb",
        "a界界界界界",
    ] {
        assert!(!frame.try_write_label(area, text, ink));
    }
    assert!(frame.try_write_label(area, "界xyz", ink));
    assert!(!frame.try_write_label(area, "stale", ink));
    let mut reference = Buffer::empty(area);
    reference.set_string(4, 3, "界xyz", ink);
    assert_eq!(frame.buffer_mut(), &reference);

    let mut next = Frame::fresh(&mut grid);
    assert!(!next.try_write_label(Rect::new(4, 3, 4, 1), "界xyz", ink));
    assert_eq!(next.buffer_mut(), &Buffer::empty(area));
}

#[test]
fn sparse_edits_across_utf8_boundaries_match_full_paints() {
    let area = Rect::new(7, 2, 96, 1);
    let mut grid = Buffer::empty(area);
    let ink = Style::new().fg(Color::Green);
    for i in 0..65 {
        for middle in ["界Aか", "畑Bき", "A京海", "語海C"] {
            let text = format!("{}{middle}{}", "a".repeat(i), "京".repeat(12));
            let previous = grid.clone();
            let mut frame = Frame::fresh(&mut grid);
            assert!(frame.try_write_label(area, &text, ink));
            let mut expected = Buffer::empty(area);
            expected.set_string(7, 2, &text, ink);
            assert_eq!(frame.buffer_mut().as_slice(), expected.as_slice());
            assert_eq!(
                grid.row_damage(&previous, 2),
                expected.row_damage(&previous, 2)
            );
        }
    }
}

#[test]
fn clipped_labels_match_fresh_cells_damage_and_ansi_across_swaps() {
    let area = Rect::new(4, 3, 32, 2);
    let mut scratch = Buffer::empty(area);
    let mut shown = scratch.clone();
    let mut previous = scratch.clone();
    let ink = Style::new().fg(Color::Green);
    let blue = Style::new().bg(Color::Blue);
    let astronaut = "x🧑🏽‍🚀";
    for (step, (text, width, base, style)) in [
        (astronaut, 2, blue, ink), // The final cluster cannot fit.
        ("abc", 3, blue, ink),
        (astronaut, 3, blue, ink),
        ("e\u{301}❤️", 3, blue, ink),
        (astronaut, 8, blue, ink), // Scratch matches, shown differs.
        ("e\u{301}❤️", 1, blue, ink),
        (astronaut, 2, blue, ink),
        ("e\u{301}❤️", 3, blue, ink),
        (astronaut, 3, blue, ink),
        ("e\u{301}❤️", 3, Style::new(), ink),
        (astronaut, 3, blue, ink.add_modifier(Modifier::BOLD)),
        ("🇵🇱", 2, blue, ink),
        ("a\t界\n", 4, blue, ink),
        ("", 5, blue, ink),
    ]
    .into_iter()
    .enumerate()
    {
        let mut frame = Frame::fresh(&mut scratch);
        frame.set_screen_background(base);
        let mut reference = Buffer::empty(area);
        reference.set_style(area, base);
        for (y, label, limit) in [(3, text, width), (4, "keep 👩‍💻", 10)] {
            frame.write_label_clipped(Rect::new(4, y, limit, 1), label, style);
            reference.set_stringn(4, y, label, limit.into(), style);
        }
        assert_eq!(frame.buffer_mut(), &reference, "step {step}");
        for y in 3..5 {
            assert_eq!(
                scratch.row_damage(&shown, y),
                reference.row_damage(&previous, y)
            );
        }
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        write_ansi(&mut actual, &scratch, (step > 0).then_some(&shown)).unwrap();
        write_ansi(&mut expected, &reference, (step > 0).then_some(&previous)).unwrap();
        assert_eq!(actual, expected, "step {step}");
        previous = reference;
        std::mem::swap(&mut scratch, &mut shown);
    }
}

#[test]
fn measured_labels_respect_mutations_and_caller_layout() {
    let area = Rect::new(2, 1, 16, 1);
    let mut grid = Buffer::empty(area);
    let mut expected = grid.clone();
    let style = Style::new();
    let text = "a👩‍💻b";
    expected.set_string(2, 1, text, style);
    for _ in 0..2 {
        let mut frame = Frame::fresh(&mut grid);
        assert!(!frame.try_write_label(area, text, style));
        frame.write_label_clipped(area, text, style);
        assert_eq!(frame.buffer_mut(), &expected);
    }
    grid[(4, 1)].link = Some(Arc::new(Hyperlink::new(1, "other".into())));
    grid[(12, 1)].set_char('!');
    let mut frame = Frame::fresh(&mut grid);
    frame.write_label_clipped(area, text, style);
    assert_eq!(frame.buffer_mut(), &expected);

    let mut frame = Frame::new(&mut grid);
    frame.write_label_clipped(Rect::new(3, 1, 1, 1), "x界", style);
    expected.set_stringn(3, 1, "x界", 1, style);
    assert_eq!(frame.buffer_mut(), &expected);
}
