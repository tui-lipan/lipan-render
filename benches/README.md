# Grid benchmarks

The [harness](grid.rs) prepares styled text, then times painting, comparing
cells, encoding ANSI and flushing a buffered file. It uses one persistent
scratch buffer and two prepared reference grids. An A/B change therefore
overwrites the prior text, even when a host with two swapped buffers would
find a match. The timer excludes input generation, PTY transport and display.

From the repository root on Linux, choose an available logical CPU and
a memory-backed directory. A release build needs Rust 1.96 or later.

```sh
TMPDIR=/dev/shm taskset -c 3 cargo bench --locked --bench grid
TMPDIR=/dev/shm taskset -c 3 cargo bench --locked --bench grid -- --raw sparse-200-60
```

Use the default report for a quick comparison. For detailed runs rotate
the order of binaries, use the same CPU, and record the compiler, processor
and load. Compare bytes as well as time. Pass a case and an empty directory
to save forward and reverse streams for verification.

Use `cargo bench --locked --bench grid -- --labels` for six additional
160×50 frame workloads. The [processor comparison](../docs/processors.md)
runs both suites against 0.1.1 and checks all three ANSI streams per case.

## Sparse emoji edits

Run `cargo bench --locked --bench emoji` for CSV samples of segmentation,
painting prepared runs, normal painting and ANSI output into memory.
The benchmark checks every timed paint against a fresh grid and replays
the initial and differential output through lipan-vt with clustering
enabled. See the [trace, timing boundaries and results](../docs/results/emoji/).

Run `cargo bench --locked --bench emoji -- --reuse` to measure complete paints
with two rotating buffers. It checks cells and exact ANSI bytes against fresh
string writes. See the [paired comparison](../docs/results/emoji/reuse.md)
for the baseline build and retained memory.
