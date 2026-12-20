# Compare the renderer across processors

Use the [qualification workflow](../.github/workflows/qualify.yml) or run
the same [driver](../benches/processors.py) from a full checkout on Linux
or macOS. Run on a quiet machine with a native Rust toolchain, Python 3.9+,
a C17 compiler and a new results directory. To pin to CPU 3 on Linux, put
`taskset -c 3` before the Python command.

```sh
export RUSTUP_TOOLCHAIN=1.96.0
python3 benches/processors.py target/comparison --termbox2 --blocks 12
```

The workflow runs on demand and on pushes to `qualify/**`. Each runner
uploads its own results. Check the detected model and architecture in
`host.json` before assigning a processor family. Hosted Linux hardware
can vary. A macOS VM can conceal the chip model. Leave unobserved platforms
open and run the same command on a known machine to fill gaps.

## Method

The driver archives [0.1.1](https://github.com/tui-lipan/lipan-render/tree/v0.1.1)
and the committed HEAD, installs HEAD's grid benchmark in both archives,
and builds each with its own lockfile and target directory. Local uncommitted
edits are excluded. Both packages may have the same version. Linux uses
the first allowed logical CPU and prefers /dev/shm for output. macOS uses
normal scheduling and temporary files. File system, virtualization and
scheduling costs affect the timing. Compare paired changes within each
machine and avoid attributing differences between machines to the CPU alone.

The [16 grid cases](results/METHOD.md) run unchanged by default. Six
additional `--labels` cases paint 50 rows of 160 columns each through a fresh
frame on recycled storage. They cover changing, static and sparsely edited
ASCII/CJK text, one CJK letter surrounded by ASCII, combining accents and
emoji sequences. The 0.1.1 compatibility method always declines the label.
When available, the renderer's own `try_write_label` takes precedence. Both
versions use the same general writer for declined labels. Timings include
ANSI encoding and buffered flush. They exclude UI layout and PTY transport.

1. Compare bytes from the initial screen and both transitions. A mismatch
   stops the trial. `ansi.json` records SHA-256 digests in that order.
2. Run paired blocks with shuffled case order and alternating first
   version. Every process warms up for 32 updates. Each measured byte
   count must agree with the corresponding transition. `samples.csv.gz`
   contains the individual timings and sizes. Even samples go forward.
3. `pairs.csv` records process medians and 100 × (candidate / base − 1)
   per pair. `summary.csv` reports medians of those columns. Negative time
   changes mean faster updates. Review all pairs before drawing conclusions.

## Competitive comparison

The workflow uses 12 blocks and includes [termbox2 2.7.0](https://github.com/termbox/termbox2/tree/0e801fd9808a94dbded47ddf86bea4f93049d64d)
on all 16 grids. Omit `--termbox2` to skip this comparison and the download.
The driver checks the header's SHA-256 digest before compiling the
[C adapter](../benches/peer/termbox.c) at `-O3` with 32-bit attributes.
The upstream header remains in the temporary build directory.

- [Export](../benches/peer/replay.rs) the same prepared runs from Rust,
  with truecolor foregrounds and backgrounds on the two styled workloads.
  Set `TERM=xterm-256color`. A private PTY supplies geometry only.
- Time the complete back buffer redraw with `tb_set_cell` for ASCII
  and `tb_print` for double-width text, then `tb_present` including the
  flush to a temporary file. Exclude initialization, input parsing,
  rewinding and teardown from timing.
- Replay each initial grid and both updates in lipan-vt 0.2.0. Compare
  every terminal cell against the Rust trace, including glyphs, width flags,
  attributes and colors. Differences in cursor position and ANSI encoding
  are allowed. The peer has its own output length checks and
  `termbox2-ansi.json` digests.
- Every sequence of six blocks uses all six orders of the three binaries.
  `termbox2.csv` records each order, process medians and the ratio of
  termbox2 time to candidate time. Values above one mean Lipan was faster.
  The two Lipan revisions alone contribute to `summary.csv`.

For a smoke test use `--blocks 2`. These comparisons measure the adapters
on prepared data. Real application latency and front-end layout require
separate trials. Adapter improvements are welcome, including changes
that improve competitors' results while preserving the measured work.
