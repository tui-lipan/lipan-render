# Grid rendering and application measurements

All trials ran on 20 December 2026 in Poland. The grid driver paints prepared runs,
detects changes and flushes ANSI to a memory file. The application driver
times a key through event handling, layout, rendering and PTY output.

The Linux x86-64 workstation used a Ryzen 7 9700X, performance governor,
boost enabled, Rust 1.96.1, and release defaults. The pre-extraction reference was
tui-lipan 1ee3f1db. Initially we tested cb3546f0 with lipan-render d95c60c.
The confirmation used 0c50c475 with lipan-render 2a73398. Each standalone
driver used its corresponding renderer commit. Grid workers ran on logical CPU 3,
their driver on CPU 0. In the initial and confirmation trials, applications ran concurrently on CPU 2,
their driver on CPU 1. Other desktop activity and SMT siblings were not
isolated. These figures characterize one machine and these adapters.

## Run the standalone renderer

Use the repository checkout, a release build, and a memory-backed temporary
directory for the buffered output file. On Linux, select an available CPU.
The following commands print one median per case, then individual nanoseconds
and bytes for one case. The third command saves an initial screen and the
two transitions to a fresh directory.

```sh
export TMPDIR=/dev/shm
taskset -c 3 cargo bench --locked --bench grid
taskset -c 3 cargo bench --locked --bench grid -- --raw row-200-60
out=$(mktemp -d)
cargo bench --locked --bench grid -- row-200-60 "$out"
cat "$out/0.ans" "$out/1.ans" "$out/2.ans" | sha256sum
```

Compare the digest to the corresponding `lipan-render` row in
[replay.csv](replay.csv) when using the same build. The digest covers complete
output bytes. Equivalent terminal states can have different encodings.

## Grid protocol

The [driver](../../benches/grid.rs) prepares two grids. Both cycle lowercase
letters by row-major position. The second grid uppercases nothing, the center
cell, the center row, every 333rd cell from zero, or every cell. Wide text
alternates 界 and 海. Syntax and gradient change text and both use true color,
with a new foreground every six columns or every column respectively.

A single scratch buffer receives each complete paint. Prepared previous
frames alternate. This matters because hosted presentation can instead swap
two paint buffers and encounter identical contents two frames later. The grid
timings exclude generating input, application logic, layout, rewinding the
file, parsing and display. Each update includes a complete repaint, comparison,
ANSI encoding and flush. The standalone driver uses a 64 KiB buffered file on
tmpfs. The other adapters use memory files and their own output interfaces.
Each path owns its conventions for cursor motion, styles and clearing.
The framework and standalone encoders share the cell grid. They are two paths
through the same renderer family.

In the initial trial each case rotated 14 paths over 14 blocks with seed 47913. Each path occupied
every scheduled position once. The 11 peers were Ratatui 0.30.2, termbox2
2.7.0, libvaxis f5d0596, Vaxis Go 0.18.0, ncursesw 6.6, OpenTUI 0.9.17,
Termwiz 0.23.3, Notcurses 3.0.18, uncurses 0.0.9, Ultraviolet 39a2990 and
Tcell 3.6.0. The ncursesw adapter only covers unstyled ASCII. The three
Lipan paths were the [pre-extraction framework](https://github.com/tui-lipan/tui-lipan/tree/1ee3f1db80283028d7eadb2cf4cb286104a2d729),
the integrated framework and the standalone crate. We compare each new path
with the fastest of the supported peers and separately compare integrated
timings to the pre-extraction path.

We checked initial output and transitions in both directions with libvterm
0.3.3 against the expected text, wide positions, foreground, background and
common attributes. Termwiz color syntax was normalized for the replay checker
only. We verified every timed output length in both directions. The checks
do not assess arbitrary graphemes, graphics, cursor appearance or lost frames.

[grids.csv](grids.csv) stores process medians, timed sample counts after 32
warmups and byte lengths for each direction. The summary uses the median
of process medians. Paired time changes are the median of 100 ×
(candidate time / reference time − 1) within each block. Lower times are better.

In [confirmation](confirmation/grids.csv) we ran 14 more blocks of seven
paths. Each path occupied every position twice. We retained the initial
framework build and standalone renderer as `interim-integrated` and
`interim-alone`. The updated versions are `tui-lipan` and `lipan-render`.
We included the same reference plus termbox2 and libvaxis because one
or the other was the fastest peer in each case on the first run. The
[trace digests](confirmation/replay.csv) retain earlier validation of
identical binaries. Each new executable underwent fresh replay checks.

For the [0.1.1 run](patch/grids.csv) we used tui-lipan d7998409 with
lipan-render 844b55b. We repeated the initial 14-position rotation and all
11 external peers on the same cores, without concurrent application runs.
The [verification results](patch/replay.csv) include fresh replay of rebuilt
executables and the prior replay records for identical external drivers and
the reference. Timed length checks covered all 907,872 updates. None of the
16 workloads tests underline changes. See the [ANSI tests](../../tests/ansi.rs)
for explicit coverage of the output policy.

## Application protocol

All apps present an 80 × 24 PTY with one selection in a 20-item list.
The ordinary Lipan app rebuilds one multiline text label. The live variant
uses two changed labels and enables terminal-rust. Each fresh process receives
eight warmups, one idle second, 80 rapid inputs and 32 paced inputs with
seeded 41–77 ms delays. Each next input waits until libvterm reconstructs the
expected full text, including the vacated marker. Latency ends on the read
containing the last required byte. Final parsing, trailing controls and
physical refresh are outside the timer. Byte counts include the drain.
CPU time sums all process threads, and PSS measures proportional resident
memory. Frame caps and scheduling policy affect results.

The four framework paths ran alongside Bubble Tea 2.3.0, Cursive 0.21.1,
Ink 8.0.0, iocraft 0.9.7, OpenTUI Core 0.9.17 with Bun, Textual 8.2.8
and Vercel TUI 0.5.0. Eleven blocks rotate all 11 positions.
[applications.csv](applications.csv) stores two rows per process. Reported
p95 is the median of nearest-rank process p95s. The compiler flag samples
the process list at trial boundaries and cannot catch every interruption.
The [confirmation](confirmation/applications.csv) rotated just the four
reference and updated paths through eight blocks on the same cores.
The ordinary app uses default features disabled. The live variant adds
terminal-rust. Both used the default release library profile and rustc -O
to link the list app against it.

The [extended application trial](extended/applications.csv) ran separately
from the grid tests with the same four binaries. We moved the driver to
CPU 0 and workers to CPU 3, rotated 12 blocks, changed the application-order
seed from 8926 to 9642 and the delay seed from 137 to 983, and increased
the number of paced keys from 32 to 48 per process.

## Smaller experiments

[exploration.csv](exploration.csv) records three independent sweeps of the
200 × 60 standalone cases on CPU 3 against d95c60c. Each trial rotates all
variants once through each position. The variants combine the following changes.

| Name | Change |
| --- | --- |
| standalone | Unmodified d95c60c |
| inline, style, inline_damage, inline_clear, inline_change | Force inlining of same_output, same_output_style, ascii_damage, clear_crossing or changed_bytes respectively |
| equal | Duplicate the equality guard in changed_bytes as a control |
| skip | Skip left glyph repair at the first column |
| delay | Repair both edges after the tracked ASCII fast path |
| chunk2, chunk4, chunk8 | Overwrite glyphs in groups of two, four or eight |
| assign | Update the ASCII payload in place, falling back to replacement |
| edge | Treat differences at both ends of a row as a full change |

[intermediate.csv](intermediate.csv) pairs the integrated framework
`reference` with `initial` and `combined` (delay + inline + inline_damage)
in nine blocks on CPU 2. A separate integrated sweep with the additional
chunk8 change in [groups.csv](groups.csv) used nine pairs on CPU 3. The
framework archive was cb3546f0 and the scratch variants started at d95c60c.
These exploratory timings helped choose the final implementation.
They are sensitive to background load, code placement and executable layout.

## Recalculate

Run `python3 analyze.py` from this directory. The script checks rotation
coverage and byte counts in the published measurements. The external adapter
sources and PTY driver came from a separate local `tui-benchmarks` checkout at
f3a3bb3. They are unavailable in this repository. Readers can rerun the
standalone benchmark and recalculate comparisons from the process data here.
