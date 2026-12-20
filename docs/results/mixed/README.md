# Mixed rows across processors

On 20 December 2026 we compared [56f2c84](https://github.com/tui-lipan/lipan-render/tree/56f2c84)
with [0.1.1](https://github.com/tui-lipan/lipan-render/tree/v0.1.1). Each run
used the same Rust driver in both builds. A separate C adapter consumed the
same prepared input for the original 16 grids. The additional six label
tests compare two Lipan revisions. See [the reproduction guide](../../processors.md).

## Label painting through buffered ANSI output

Median of 12 paired time changes, in percent. Lower is faster. Each update
paints a fresh 160 × 50 frame on recycled storage. Unlike the hosted A/B
experiment the scratch grid holds the immediately preceding paint.

| Processor and records | Changing mixed | Static mixed | Sparse mixed | Mostly ASCII | Combining | Emoji |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Ryzen 7 9700X](ryzen/) | −53.2 | −87.2 | −81.4 | −30.6 | −1.1 | −0.6 |
| [Xeon 6975P-C](xeon/) | −53.0 | −84.7 | −79.1 | −32.9 | +0.1 | −0.3 |
| [Core i7-8700B](i7/) | −48.5 | −85.7 | −80.6 | −34.6 | +3.5 | +1.3 |
| [Apple M1 virtual](m1/) | −54.9 | −85.2 | −78.4 | −28.8 | −0.3 | −0.8 |

A fitting ASCII/CJK label avoids general segmentation. Row metadata lets
a fresh paint preserve exact matches and narrow sparse changes. Every
combining and emoji case still uses general grapheme segmentation. Visible
cells and ANSI bytes agreed across Lipan revisions in all 22 cases.

## Competitive check

Both engines redraw the back buffer and emit changes to a file. Lipan had
the lower paired time in all 16 shared cases on each of the four machines.
The table shows only the dense 200 × 60 ASCII update. Times are separate
medians in µs. The ratio is the median of within-block ratios.

| Processor | Lipan | termbox2 2.7.0 | termbox2 time / Lipan time |
| --- | ---: | ---: | ---: |
| Ryzen 7 9700X | 6.37 | 41.09 | 6.43× |
| Xeon 6975P-C | 12.35 | 86.52 | 7.00× |
| Core i7-8700B | 26.16 | 260.00 | 9.95× |
| Apple M1 virtual | 14.60 | 99.50 | 6.84× |

Each comparison checked 184,032 timed byte lengths. The 48 peer terminal
states matched Lipan's cells in lipan-vt. The comparison covers one external
engine. See the [earlier multi-engine study](../) for other adapters.
These timings exclude layout, PTY ingestion and display latency.

## Regressions and limits

The [first run](https://github.com/tui-lipan/lipan-render/actions/runs/50625322941)
showed a repeatable slowdown of 4.9% in large CJK grids on an
[AMD EPYC runner](epyc-interim/). We replaced a per-letter three-byte
slice check with a bounded scalar iterator. Both retain an extra letter
of lookahead before falling back to grapheme segmentation. A local
[nine-block trial](wide-trial.csv) rotated the release, initial build
(d452aee) and revised scan on CPU 5. The revised build improved the
80, 200 and 400-column CJK cases by 5.0%, 2.8% and 2.6% over the release.
All three sizes also improved in the final four-machine comparison.
The Linux runner changed vendors, so the EPYC result remains unconfirmed.

The [final CI run](https://github.com/tui-lipan/lipan-render/actions/runs/50625766998)
used hosted Linux and macOS machines. The local Ryzen ran on CPU 5, Linux,
Rust 1.96.0. Compilation targets, system libraries, storage and scheduling
all vary. On the i7 the combining case rose 3.5%. On the virtual M1 the
largest syntax case rose 3.8%, with individual pairs ranging from about
−37% to +42%. Keep the paired data when judging small changes. No
processor-specific code was added. Each directory includes process medians,
host metadata and trace digests. The driver also writes individual samples
in the CI artifacts.
