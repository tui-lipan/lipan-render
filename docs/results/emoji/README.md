# Sparse edits in emoji labels

**Grapheme processing was the largest cost** on this 160×50 trace.
Segmenting the rows and determining widths took about 109 µs per frame.
Painting prepared runs took 74 µs. Comparing complete frames and writing
their ANSI changes took about 15 µs, even for an unchanged screen.

| Frame | Segment and measure | Paint prepared runs | Normal paint | Compare and encode | Bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Unchanged | 108.51 | 73.65 | 188.02 | 14.62 | 0 |
| Five edits | 108.58 | 73.76 | 188.06 | 14.95 | 122 forward, 102 reverse |

Times in µs are medians of nine process medians, 200 samples per
case per process. [Raw samples](samples.csv) include both directions.
The first two columns are separate diagnostic passes. Normal painting
already includes segmentation and cell updates. Its cost also includes
the label and CJK eligibility checks. The passes have different memory
access patterns, so adding them only approximates a normal paint.

## Trace and checks

The [driver](../../../benches/emoji.rs) extends the
[mixed-width study](../mixed/) to unchanged and sparsely edited labels.
Each row has 40 two-column emoji, each flanked by two ASCII characters.
The sequence includes a joined profession, a skin tone, a flag and a
variation selector. Rows 5, 15, 25, 35 and 45 switch the emoji at column
81 between 👩‍💻 and 🧑🏽‍🚀. All coordinates start at zero.

Each process cycles A→A, A→B, B→B and B→A, discarding the first
64 frames. Text and prepared runs are ready before timing.

1. Iterate `TextRun::next` with the remaining column limit. Pass each
   result through `black_box` without drawing.
2. Paint the precomputed runs with `Buffer::put_run`, including fresh
   frame initialization and occupancy updates.
3. Repaint all labels through `Frame::try_write_label` and the Unicode
   fallback, recycling the preceding frame's storage.
4. Call `write_ansi` with the prior reference frame and a reused byte
   vector. This includes damage discovery. PTY, flush and display latency
   are outside the measurement.

Each timed paint matched the fresh reference and the prepared paint.
Before timing, the driver replayed the initial frame, an unchanged
frame and both transitions in three-byte chunks through lipan-vt 0.2.0
with DEC mode 2027 enabled. The grid and emulator agreed with the input
on every glyph, combining scalar, lead width and continuation. Unchanged
output was empty.

The [follow-up experiment](reuse.md) measures reuse of identical whole rows
with two rotating buffers. The current driver uses `write_label_clipped`
when available. To reproduce the original study, run the commands below
at [df329f1](https://github.com/tui-lipan/lipan-render/tree/df329f1).

## Reproduce

Measured 22 December 2026 on Linux x86-64 7.3.6, Ryzen 7 9700X,
performance governor, Rust 1.96.1, lipan-render 0.1.2 at
[3ea9d0b](https://github.com/tui-lipan/lipan-render/tree/3ea9d0b)
with this benchmark added. A preliminary sequential trial on CPU 5
showed a near twofold timing shift across all phases. We discarded it
and interleaved the frame types on CPU 7. Builds and other scheduled
measurements were excluded. The [CPU counters](load.csv) show zero
busy ticks for sibling CPU 15 during all nine processes. These are
coarse /proc/stat deltas, with idle and iowait excluded from busy time.

From the repository root on Linux, select an available CPU and build
once before measuring.

```bash
set -eo pipefail
out=$(mktemp -d)
bin=$(cargo build --locked --release --bench emoji --message-format json |
    python3 -c 'import json,sys; print([e["executable"] for e in map(json.loads,sys.stdin) if e.get("executable")][0])')
for i in {1..9}; do
    taskset -c 7 "$bin" > "$out/$i.csv"
done
awk 'NR==1 {print "run,"$0} FNR>1 {print run","$0} FNR==1 {run++}' \
    "$out"/{1..9}.csv > "$out/samples.csv"
```
