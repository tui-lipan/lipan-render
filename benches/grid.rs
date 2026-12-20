//! Time a complete repaint, comparison, ANSI encoding and buffered file flush.
//! Run with TMPDIR on a memory filesystem for the Linux comparison.
#![forbid(unsafe_code)]

use lipan_render::{Buffer, Rect, Style, TerminalColor, write_ansi};
use std::env;
use std::fs::{self, File};
use std::hint::black_box;
use std::io::{self, BufWriter, Seek, Write};
use std::path::Path;
use std::time::Instant;

struct Run {
    x: u16,
    y: u16,
    width: u16,
    text: String,
    blue: Option<u8>,
}

fn prepare(area: Rect, kind: &str, changed: bool) -> Vec<Run> {
    let stride = match kind {
        "syntax" => 6,
        "gradient" => 1,
        _ => area.width,
    };
    let mut runs = Vec::new();
    for y in 0..area.height {
        for x in (0..area.width).step_by(stride.into()) {
            let width = stride.min(area.width - x);
            let text = if kind == "wide" {
                (if changed { "海" } else { "界" }).repeat(usize::from(width / 2))
            } else {
                (x..x + width)
                    .map(|column| {
                        let index = y * area.width + column;
                        let upper = changed
                            && match kind {
                                "steady" => false,
                                "single" => (column, y) == (area.width / 2, area.height / 2),
                                "row" => y == area.height / 2,
                                "sparse" => index.is_multiple_of(333),
                                "dense" | "syntax" | "gradient" => true,
                                _ => unreachable!(),
                            };
                        char::from((if upper { b'A' } else { b'a' }) + (index % 26) as u8)
                    })
                    .collect()
            };
            let blue = matches!(kind, "syntax" | "gradient")
                .then_some((y + x / stride + if changed { 91 } else { 0 }) as u8);
            runs.push(Run {
                x,
                y,
                width,
                text,
                blue,
            });
        }
    }
    runs
}

fn paint(grid: &mut Buffer, runs: &[Run]) {
    for run in runs {
        let style = match run.blue {
            None => Style::default(),
            Some(b) => Style::new()
                .fg(TerminalColor::Rgb(90, 150, b))
                .bg(TerminalColor::Rgb(12, 24, 36)),
        };
        grid.set_stringn(run.x, run.y, &run.text, run.width.into(), style);
    }
}

fn measure(
    writer: &mut BufWriter<File>,
    area: Rect,
    kind: &str,
    samples: usize,
    dump: Option<&Path>,
    raw: bool,
) -> io::Result<()> {
    let runs = [false, true].map(|phase| prepare(area, kind, phase));
    let previous = runs.each_ref().map(|input| {
        let mut frame = Buffer::empty(area);
        paint(&mut frame, input);
        frame
    });
    let mut scratch = Buffer::empty(area);
    if let Some(dir) = dump {
        // Emit the initial screen and both transitions for an external replay checker.
        for (i, phase) in [0, 1, 0].into_iter().enumerate() {
            paint(&mut scratch, &runs[phase]);
            let prior = (i != 0).then_some(&previous[1 - phase]);
            let mut out = Vec::new();
            write_ansi(&mut out, &scratch, prior)?;
            File::create_new(dir.join(format!("{i}.ans")))?.write_all(&out)?;
        }
        return Ok(());
    }

    // Only the baseline alternates. Recycled paint storage always holds the last update.
    writer.rewind()?;
    write_ansi(writer, &previous[0], None)?;
    writer.flush()?;
    let mut times = Vec::with_capacity(samples);
    let mut sizes = [0; 2];
    for step in 0..32 + samples {
        let source = step % 2;
        writer.rewind()?;
        let start = Instant::now();
        paint(&mut scratch, black_box(&runs[1 - source]));
        write_ansi(
            writer,
            black_box(&scratch),
            Some(black_box(&previous[source])),
        )?;
        writer.flush()?;
        let elapsed = start.elapsed().as_nanos();
        let size = writer.stream_position()?;
        if step < 32 {
            sizes[source] = size;
        } else {
            assert_eq!(size, sizes[source]);
            times.push(elapsed);
        }
    }
    if raw {
        for (i, time) in times.iter().enumerate() {
            println!("{time} {}", sizes[i % 2]);
        }
        return Ok(());
    }
    times.sort_unstable();
    let median = (times[samples / 2 - 1] + times[samples / 2]) as f64 / 2000.0;
    println!(
        "{kind}-{}-{},{},{median:.4},{},{}",
        area.width, area.height, samples, sizes[0], sizes[1]
    );
    Ok(())
}

fn suite(file: File) -> io::Result<()> {
    let mut writer = BufWriter::with_capacity(65_536, file);
    let mut args = env::args().skip(1).filter(|a| a != "--bench");
    let mut args = args.by_ref().peekable();
    let raw = args.next_if(|arg| arg == "--raw").is_some();
    let filter = args.next();
    let directory = args.next();
    if args.next().is_some() || (raw && (directory.is_some() || filter.is_none())) {
        return Err(io::Error::other(
            "expected [case [empty-directory]] or --raw case",
        ));
    }
    let mut found = false;
    if !raw && directory.is_none() {
        println!("case,samples,median_us,forward_bytes,reverse_bytes");
    }
    for (width, height) in [(80, 24), (200, 60), (400, 120)] {
        let area = Rect::new(0, 0, width, height);
        for (name, count) in [
            ("steady", 450),
            ("single", 450),
            ("row", 450),
            ("sparse", 450),
            ("dense", 240),
            ("wide", 200),
            ("syntax", 120),
            ("gradient", 80),
        ] {
            if width != 200 && !matches!(name, "row" | "dense" | "wide" | "syntax") {
                continue;
            }
            if let Some(case) = &filter
                && *case != format!("{name}-{width}-{height}")
            {
                continue;
            }
            let samples = match width {
                80 => count * 2,
                400 => count / 4,
                _ => count,
            };
            measure(
                &mut writer,
                area,
                name,
                samples,
                directory.as_deref().map(Path::new),
                raw,
            )?;
            found = true;
        }
    }
    if !found {
        return Err(io::Error::other("unknown case"));
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let path = env::temp_dir().join(format!("lipan-grid-{}", std::process::id()));
    let file = File::create_new(&path)?;
    #[cfg(unix)]
    fs::remove_file(&path)?;
    let result = suite(file);
    #[cfg(not(unix))]
    fs::remove_file(path)?;
    result
}
