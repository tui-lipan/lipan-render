use std::io;
use std::sync::Arc;

use lipan_render::{
    Buffer, Hyperlink, Modifier, Rect, Style, TerminalColor as Color, UnderlineStyle, write_ansi,
};
use lipan_vt::{CellAttrs as Attr, CellColor, NamedColor, Terminal};

fn send(screen: &mut Terminal, frame: &Buffer, previous: Option<&Buffer>) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_ansi(&mut bytes, frame, previous).unwrap();
    for fragment in bytes.chunks(3) {
        screen.feed(fragment);
    }
    bytes
}

#[test]
fn diff_replaces_both_halves_of_wide_glyphs_at_absolute_coordinates() {
    let mut screen = Terminal::new(4, 12, 0);
    screen.feed(b"left\x1b[2;1H*");
    let area = Rect::new(1, 1, 10, 2);
    let mut old = Buffer::empty(area);
    old.set_string(1, 1, "界okX中", Style::new());
    old.set_string(1, 2, "e\u{301}", Style::new());
    send(&mut screen, &old, None);
    assert_eq!(screen.row(1).unwrap().cells()[1].character(), '界');
    assert_eq!(screen.row(2).unwrap().cells()[1].combining(), &['\u{301}']);
    assert!(send(&mut screen, &old, Some(&old)).is_empty());

    let mut next = Buffer::empty(area);
    next.set_string(1, 1, "x ok東京", Style::new());
    let diff = send(&mut screen, &next, Some(&old));
    assert!(!diff.windows(2).any(|s| s == b"ok"));
    assert_eq!(screen.text(), "left\n*x ok東京\n\n");
    let smaller = Buffer::empty(Rect::new(1, 1, 1, 1));
    send(&mut screen, &smaller, Some(&next));
    assert_eq!(screen.text(), "left\n*  ok東京\n\n");
}

#[test]
fn resets_attributes_and_preserves_named_indexed_rgb_and_underline_changes() {
    let mut screen = Terminal::new(1, 6, 0);
    let mut frame = Buffer::empty(Rect::new(0, 0, 6, 1));
    let style = Style::new()
        .fg(Color::LightRed)
        .bg(Color::Indexed(9))
        .underline_color(Color::Rgb(7, 42, 255))
        .add_modifier(Modifier::BOLD | Modifier::DIM | Modifier::UNDERLINED);
    frame.set_string(0, 0, "abcd", style);
    frame[(1, 0)].underline = UnderlineStyle::Curly;
    frame[(2, 0)].modifier.remove(Modifier::BOLD);
    frame[(3, 0)].fg = Color::Reset;
    frame[(3, 0)].bg = Color::LightGreen;
    send(&mut screen, &frame, None);
    let row = screen.row(0).unwrap();
    let cells = row.cells();
    assert_eq!(
        cells[0].foreground(),
        CellColor::Named(NamedColor::BrightRed)
    );
    assert_eq!(cells[0].background(), CellColor::Indexed(9));
    assert_eq!(cells[0].underline(), Some(CellColor::Rgb(7, 42, 255)));
    assert!(cells[0].attributes().contains(Attr::BOLD | Attr::DIM));
    assert!(cells[1].attributes().contains(Attr::UNDERCURL));
    assert!(!cells[2].attributes().contains(Attr::BOLD));
    assert!(cells[2].attributes().contains(Attr::DIM));
    assert_eq!(cells[3].foreground(), CellColor::FOREGROUND);
    assert_eq!(
        cells[3].background(),
        CellColor::Named(NamedColor::BrightGreen)
    );
    assert_eq!(cells[4].background(), CellColor::BACKGROUND);
    assert_eq!(cells[4].attributes(), Attr::empty());

    let mut next = frame.clone();
    next[(1, 0)].underline = UnderlineStyle::Dotted;
    send(&mut screen, &next, Some(&frame));
    assert!(
        screen.row(0).unwrap().cells()[1]
            .attributes()
            .contains(Attr::DOTTED_UNDERLINE)
    );
}

#[test]
fn untrusted_glyphs_and_link_targets_cannot_emit_terminal_commands() {
    let mut screen = Terminal::new(1, 8, 0);
    let mut frame = Buffer::empty(Rect::new(0, 0, 8, 1));
    frame.put(0, 0, "\x1b]52;c;dGVzdA==\x07", 2, Style::default());
    frame.put(2, 0, "\u{9b}2J", 1, Style::default());
    frame.put(3, 0, "X\nY", 1, Style::default());
    frame.set_string(4, 0, "safe", Style::default());
    frame[(4, 0)].link = Some(Arc::new(Hyperlink::new(1, "url\x07\x1b[2J".into())));
    let bytes = send(&mut screen, &frame, None);
    assert!(!bytes.windows(2).any(|s| s == b"\x1b]"));
    assert!(!bytes.contains(&b'\n'));
    assert!(screen.drain_clipboard_events().is_empty());
    assert_eq!(screen.text(), "    safe");
}

#[test]
fn a_short_write_is_reported() {
    let frame = Buffer::empty(Rect::new(0, 0, 2, 1));
    let mut bytes = [0; 5];
    let error = write_ansi(&mut &mut bytes[..], &frame, None).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WriteZero);
}

#[test]
fn cached_ascii_cannot_inject_commands_after_a_printable_prefix() {
    let mut screen = Terminal::new(1, 8, 0);
    let mut frame = Buffer::empty(Rect::new(0, 0, 8, 1));
    let bytes = b"A\x1b[2J\x07 Z";
    frame.put_run(
        0,
        0,
        lipan_render::buffer::TextRun::Ascii(bytes),
        Style::default(),
    );
    assert_eq!(frame.ascii_row(0), Some(bytes.as_slice()));
    send(&mut screen, &frame, None);
    assert_eq!(screen.bell_count(), 0);
    assert_eq!(screen.text(), "A [2J  Z");
}

#[test]
fn rgb_prefix_reserves_the_terminator_for_three_digit_components() {
    let old = (Color::Reset, Color::Reset);
    let new = (Color::Rgb(255, 255, 255), Color::Reset);
    let mut bytes = [0; 19];
    assert_eq!(
        lipan_render::sgr::rgb_prefix(&mut bytes[..18], old, new),
        None
    );
    assert_eq!(bytes, [0; 19]);
    assert_eq!(
        lipan_render::sgr::rgb_prefix(&mut bytes, old, new),
        Some(19)
    );
    assert_eq!(&bytes, b"\x1b[38;2;255;255;255m");
}

#[test]
fn single_underline_presenter_skips_only_the_shape_change() {
    use lipan_render::output::{Changes, changes};

    let area = Rect::new(0, 0, 5, 1);
    let mut old = Buffer::empty(area);
    old.set_string(
        0,
        0,
        "a界bc",
        Style::new().add_modifier(Modifier::UNDERLINED),
    );
    let mut next = old.clone();
    for cell in next.as_mut_slice() {
        cell.underline = UnderlineStyle::Curly;
    }
    assert_eq!(next.row_damage(&old, 0), Some(0..5));
    assert_eq!(changes(Some(&old), &next).count(), 4);
    let columns = |grid: &Buffer| {
        Changes::<false>::in_area(Some(&old), grid, area)
            .map(|(x, _, _)| x)
            .collect::<Vec<_>>()
    };
    assert!(columns(&next).is_empty());
    next[(1, 0)].underline_color = Color::Blue;
    next[(4, 0)].modifier.remove(Modifier::UNDERLINED);
    assert_eq!(columns(&next), [1, 4]);
}
