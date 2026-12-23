//! Attribute the cost of repainting emoji labels, including sparse changes.
//! See benches/README.md for the measurement and replay boundaries.
#![forbid(unsafe_code)]

use lipan_render::{Buffer, Frame, Rect, Style, buffer::TextRun, write_ansi};
use lipan_vt::{CellAttrs, Terminal};
use std::hint::black_box;
use std::time::Instant;
use unicode_segmentation::UnicodeSegmentation;

const AREA: Rect = Rect::new(0, 0, 160, 50);

fn labels(edited: bool) -> Vec<String> {
    (0..AREA.height)
        .map(|y| {
            let mut row = String::new();
            for i in 0..40 {
                row.push('a');
                if edited && y % 10 == 5 && i == 20 {
                    row.push_str("🧑🏽‍🚀");
                } else {
                    row.push_str(["👩‍💻", "👍🏽", "🇵🇱", "❤️"][i % 4]);
                }
                row.push('b');
            }
            row
        })
        .collect()
}

// The same segmentation and width operations as the Unicode fallback.
fn segment<'a>(rows: &'a [String], mut visit: impl FnMut(u16, u16, TextRun<'a>)) {
    for (y, row) in rows.iter().enumerate() {
        let mut text = row.graphemes(true);
        let mut x = 0;
        while let Some(run) = TextRun::next(&mut text, AREA.width - x) {
            let width = run.width();
            visit(x, y as u16, run);
            x += width;
        }
        assert_eq!(x, AREA.width);
        assert!(text.as_str().is_empty());
    }
}

// Run this driver against the pre-reuse revision too. In newer builds
// the inherent Frame method takes precedence over this fallback.
#[allow(dead_code)]
trait Baseline {
    fn write_label_clipped(&mut self, row: Rect, text: &str, style: Style);
}

impl Baseline for Frame<'_> {
    fn write_label_clipped(&mut self, row: Rect, text: &str, style: Style) {
        if !self.try_write_label(row, text, style) {
            self.buffer_for_rows(row)
                .set_stringn(row.x, row.y, text, row.width.into(), style);
        }
    }
}

fn paint(grid: &mut Buffer, rows: &[String], width: u16) {
    let mut frame = Frame::fresh(grid);
    frame.set_screen_background(Style::new());
    for (y, text) in rows.iter().enumerate() {
        frame.write_label_clipped(Rect::new(0, y as u16, width, 1), text, Style::new());
    }
    frame.buffer_mut();
}

fn reuse_case(name: &str, rows: [Vec<String>; 2], widths: [u16; 2]) {
    let reference = [0, 1].map(|i| {
        let mut grid = Buffer::empty(AREA);
        for (y, text) in rows[i].iter().enumerate() {
            grid.set_stringn(0, y as u16, text, widths[i].into(), Style::new());
        }
        grid
    });
    let mut scratch = Buffer::empty(AREA);
    let mut shown = Buffer::empty(AREA);
    let mut samples = Vec::new();
    let mut bytes = Vec::new();
    let mut expected = Vec::new();
    // A,A,B,B makes each scratch buffer switch inputs on every reuse.
    // Check both the transitions and the unchanged presentations.
    for step in 0..232 {
        let i = step / 2 % 2;
        let start = Instant::now();
        paint(&mut scratch, black_box(&rows[i]), widths[i]);
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(scratch, reference[i]);
        bytes.clear();
        expected.clear();
        write_ansi(&mut bytes, &scratch, (step > 0).then_some(&shown)).unwrap();
        let prior = step.checked_sub(1).map(|p| &reference[p / 2 % 2]);
        write_ansi(&mut expected, &reference[i], prior).unwrap();
        assert_eq!(bytes, expected);
        std::mem::swap(&mut scratch, &mut shown);
        if step >= 32 {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    println!("{name},{}", (samples[99] + samples[100]) / 2);
}

fn reuse() {
    let full = [AREA.width; 2];
    println!("case,median_paint_ns");
    reuse_case("unchanged", [labels(false), labels(false)], full);
    reuse_case("sparse", [labels(false), labels(true)], full);
    reuse_case("width", [labels(false), labels(false)], [160, 158]);
    let mut dense = labels(false);
    for row in &mut dense {
        row.replace_range(..1, "z");
    }
    reuse_case("dense", [labels(false), dense], full);
    for (name, icons) in [
        ("jobs", ["✓", "🔧", "⏳", "🧑🏽‍💻", "✗"]),
        ("simple", ["A", "B", "C", "京", "海"]),
    ] {
        let rows = [false, true].map(|edited| {
            (0..AREA.height)
                .map(|y| {
                    let changed = edited && y % 10 == 5;
                    let icon = icons[(usize::from(y) + usize::from(changed)) % icons.len()];
                    let count = 10 + u16::from(changed);
                    format!("{icon}  build-{y:02}   linux-x86_64   {count}/20 tests")
                })
                .collect()
        });
        reuse_case(name, rows, full);
    }
}

fn prepared(grid: &mut Buffer, runs: &[(u16, u16, TextRun<'_>)]) {
    let mut frame = Frame::fresh(grid);
    frame.set_screen_background(Style::new());
    for row in runs.chunk_by(|a, b| a.1 == b.1) {
        let y = row[0].1;
        let buffer = frame.buffer_for_rows(Rect::new(0, y, AREA.width, 1));
        for &(x, _, ref run) in row {
            #[expect(clippy::needless_match, reason = "TextRun is neither Copy nor Clone")]
            let run = match *run {
                TextRun::Ascii(s) => TextRun::Ascii(s),
                TextRun::Cluster(s, w) => TextRun::Cluster(s, w),
            };
            buffer.put_run(x, y, run, Style::new());
        }
    }
    frame.buffer_mut();
}

fn verify(frames: &[Buffer; 2], rows: &[Vec<String>; 2]) {
    let mut screen = Terminal::new(AREA.height, AREA.width, 0);
    screen.feed(b"\x1b[?2027h");
    let mut previous = None;
    for phase in [0, 0, 1, 0] {
        let frame = &frames[phase];
        let mut bytes = vec![];
        write_ansi(&mut bytes, frame, previous).unwrap();
        assert_eq!(bytes.is_empty(), previous == Some(frame));
        for fragment in bytes.chunks(3) {
            screen.feed(fragment);
        }
        for y in 0..AREA.height {
            let row = screen.row(usize::from(y)).unwrap();
            let cells = row.cells();
            for (i, glyph) in rows[phase][usize::from(y)].graphemes(true).enumerate() {
                // Each token is one ASCII column, one two-column emoji, then one ASCII.
                let x = (i / 3 * 4 + [0, 1, 3][i % 3]) as u16;
                let lead = &frame[(x, y)];
                let cell = &cells[usize::from(x)];
                let wide = i % 3 == 1;
                assert_eq!(lead.symbol(), glyph);
                assert_eq!(lead.width(), if wide { 2 } else { 1 });
                assert_eq!(cell.attributes().contains(CellAttrs::WIDE_CHAR), wide);
                assert!(!cell.attributes().intersects(CellAttrs::SPACERS));
                assert!(
                    std::iter::once(cell.character())
                        .chain(cell.combining().iter().copied())
                        .eq(glyph.chars())
                );
                if wide {
                    let spacer = &frame[(x + 1, y)];
                    assert_eq!((spacer.width(), spacer.offset()), (0, 1));
                    assert!(
                        cells[usize::from(x) + 1]
                            .attributes()
                            .contains(CellAttrs::WIDE_CHAR_SPACER)
                    );
                }
            }
        }
        previous = Some(frame);
    }
}

fn main() {
    if std::env::args().any(|arg| arg == "--reuse") {
        return reuse();
    }
    let rows = [labels(false), labels(true)];
    let runs = rows.each_ref().map(|labels| {
        let mut runs = Vec::new();
        segment(labels, |x, y, run| runs.push((x, y, run)));
        runs
    });
    let frames = rows.each_ref().map(|labels| {
        let mut grid = Buffer::empty(AREA);
        paint(&mut grid, labels, AREA.width);
        grid
    });
    assert!(frames[0] != frames[1]);
    verify(&frames, &rows);
    let mut scratch = Buffer::empty(AREA);
    let mut decoded = Buffer::empty(AREA);
    let mut bytes = Vec::with_capacity(65_536);
    println!("case,sample,segment_ns,prepared_ns,paint_ns,output_ns,bytes");
    // A→A, A→B, B→B, B→A. Every sample has the prior paint in scratch.
    for step in 0..464 {
        let phase = [0, 1, 1, 0][step % 4];
        let previous = &frames[step / 2 % 2];
        let case = if step % 2 == 0 { "unchanged" } else { "sparse" };
        let labels = black_box(&rows[phase]);
        bytes.clear();
        let start = Instant::now();
        segment(labels, |_, _, run| {
            black_box(run);
        });
        let segmented = Instant::now();
        prepared(&mut decoded, black_box(&runs[phase]));
        let prepainted = Instant::now();
        paint(&mut scratch, labels, AREA.width);
        let painted = Instant::now();
        write_ansi(&mut bytes, &scratch, Some(previous)).unwrap();
        let done = Instant::now();
        assert!(scratch == frames[phase] && decoded == scratch);
        if step >= 64 {
            println!(
                "{case},{},{},{},{},{},{}",
                step / 2 - 32,
                (segmented - start).as_nanos(),
                (prepainted - segmented).as_nanos(),
                (painted - prepainted).as_nanos(),
                (done - painted).as_nanos(),
                black_box(&bytes).len()
            );
        }
    }
}
