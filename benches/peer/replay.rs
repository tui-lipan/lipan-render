// This module is compiled inside the scratch copy of the Rust grid driver.
// Export its exact prepared runs, then compare the two ANSI streams.
pub fn compare() -> io::Result<()> {
    use lipan_vt::Terminal;
    use std::process::Command;

    let mut args = env::args().skip(1);
    let case = args.next().unwrap();
    let reference = args.next().unwrap();
    let executable = args.next().unwrap();
    let mut fields = case.split('-');
    let kind = fields.next().unwrap();
    let w = fields.next().unwrap().parse().unwrap();
    let h = fields.next().unwrap().parse().unwrap();
    let area = Rect::new(0, 0, w, h);
    let mut input = BufWriter::new(File::create_new("runs")?);
    let runs = prepare(area, kind, false);
    writeln!(input, "{w} {h} {} {}", runs.len(), u8::from(kind == "wide"))?;
    for frame in [runs, prepare(area, kind, true)] {
        for run in frame {
            let blue = run.blue.map_or(-1, i32::from);
            writeln!(
                input,
                "{} {} {} {blue} {}",
                run.x, run.y, run.width, run.text
            )?;
        }
    }
    input.flush()?;
    let result = Command::new(executable)
        .arg("0")
        .stdin(File::open("runs")?)
        .status()?;
    assert!(result.success(), "{case}: peer failed, {result}");
    let mut expected = Terminal::new(h, w, 0);
    let mut actual = Terminal::new(h, w, 0);
    for i in 0..3 {
        let file = format!("{i}.ans");
        expected.feed(&fs::read(Path::new(&reference).join(&file))?);
        actual.feed(&fs::read(file)?);
        for y in 0..usize::from(h) {
            assert_eq!(
                expected.row(y).unwrap().cells(),
                actual.row(y).unwrap().cells(),
                "{case} frame {i} row {y}"
            );
        }
    }
    Ok(())
}
