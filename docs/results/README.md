# Renderer and application qualification

The [mixed-width follow-up](mixed/) includes a reproducible termbox2 comparison on four processors.

For the original study, the [protocol](METHOD.md) includes the standalone bench command and scope
of the comparison. Run `python3 analyze.py` to recalculate the tables from
the process-level data here. Timings are local Linux measurements.

## 0.1.1 grid qualification, 20 December 2026

Both the standalone renderer and the integrated framework beat the fastest
supported external peer in all 16 cases. We repeated the complete comparison
with 11 peers after making underline-shape comparisons depend on presenter
support. See the [3,038 process measurements](patch/grids.csv) and
[217 replay records](patch/replay.csv). Each integrated case matched the
original framework output byte for byte. Standalone output matched the
prior confirmation in all 16 cases.

At 200 × 60, a complete dense ASCII update took 6.39 µs standalone, 6.44 µs
integrated and 41.52 µs with termbox2. Compared with the pre-extraction
framework, median paired integrated time improved in 15 cases. The sparse
update cost 1.5% more, about 50 ns. The grid suite does not measure underline
changes. Dedicated tests cover that behavior. The application results below
are from 0.1.0.

## 0.1.0 grid confirmation, 20 December 2026

At 200 × 60, both the standalone and integrated renderer led the two fastest
external peers from the first trial. They also led at 80 × 24 and 400 × 120.
This confirmation repeated termbox2 and libvaxis. The initial 0.1.0 trial
compared with all 11 peers.

Median µs per complete repaint through ANSI flush on Linux, Ryzen 7 9700X.
The reference is the framework before extraction. See [process medians](confirmation/grids.csv)
for all sizes, bytes and individual timings.

| Case | Reference | Integrated | Standalone | Fastest external |
| --- | ---: | ---: | ---: | ---: |
| Unchanged | 1.503 | 1.443 | 1.402 | termbox2 20.829 |
| Cell | 1.723 | 1.663 | 1.613 | termbox2 21.025 |
| Row | 1.794 | 1.701 | 1.663 | termbox2 21.311 |
| Sparse | 3.572 | 3.562 | 3.447 | termbox2 21.857 |
| ASCII | 7.414 | 6.680 | 6.457 | termbox2 42.601 |
| Wide CJK | 43.019 | 41.694 | 41.126 | libvaxis 115.597 |
| Syntax | 100.666 | 95.108 | 93.342 | termbox2 104.866 |
| RGB | 285.957 | 278.828 | 253.360 | libvaxis 301.877 |

Median paired update time decreased for the integrated path in 15 of 16
cases. At 80 × 24, CJK took 0.5% longer. The framework again matched
all 16 original ANSI digests. Both 0.1.0 rounds together verified 1,369,648
timed update lengths. Speed and output volume are separate observations.
For one cell the standalone writer sent 18 bytes including a style reset.
The framework emitted 14 and termbox2 sent 10.

## Initial comparison

The first trial compared 11 external grid renderers with three Lipan paths.
The integrated build and standalone crate both led all 16 cases against the
supported peers. The integrated path still took 8–11% longer on small ASCII
updates than the framework at 1ee3f1db. All 16 integrated ANSI traces matched
the original byte for byte. The standalone path also passed replay, including
the extra resets that let it operate without a frame manager.

In [the PTY comparison](applications.csv), ordinary list updates took 10.23 µs
rapid and 70.06 µs paced in the integrated framework. The reference measured
10.24 and 74.24 µs. Paired time changes were +0.6% and −0.2%. Updating just
the two selected labels gave +0.4% and −5.8% with the same comparison.
Compiler processes were visible at the boundaries of blocks 0 and 1.
Excluding these two blocks gave ordinary changes of +1.2% and −2.1%.
The distribution of scheduling delays changes the ratio of separate medians.

## Where the time went

In Linux performance samples, comparing CJK cells consumed about 14% of cycles
in a separate call to `Cell::same_output`. On unchanged rows, style checks,
old glyph edge handling and ASCII damage were visible in the profile.
We tested inlining the cell and row comparisons and avoiding glyph edge repair
inside a tracked ASCII run. This helped small updates but the dense ASCII
update was still about 7% slower at 200 × 60. About 61% of sampled cycles
then fell in the glyph overwrite loop.

Updating known ASCII glyphs in groups of eight improved the dense case.
Groups of two and four gave smaller gains on this machine. Inlining the byte
range scan separately hurt sparse updates by about 12%. The exploratory
profiles include initialization, driver work and teardown. Attribution can
shift with code layout. The later paired timings are the basis for release
decisions.

## Application follow-up

In the [eight-block confirmation](confirmation/applications.csv), paired
ordinary list latency rose 2.8% rapid and 10.7% paced. Compiler activity
overlapped the first four blocks. We tested the same binaries on a different
CPU pair, with a different delay seed and 48 paced keys per process. None of
the 12 [extended blocks](extended/applications.csv) recorded a compiler at
the sample boundaries.

| Update | Input | Reference µs | Integrated µs | Paired time change |
| --- | --- | ---: | ---: | ---: |
| Ordinary list | Rapid | 9.889 | 9.947 | +0.5% |
| Ordinary list | Paced | 50.791 | 54.112 | −1.0% |
| Live labels | Rapid | 7.462 | 7.527 | +0.2% |
| Live labels | Paced | 42.911 | 37.336 | −13.2% |

The larger slowdown did not repeat. The two time columns are separate
medians. Paired changes use the ratio within each block and can differ
even in direction. In particular, ordinary paced latency varied enough
that we cannot claim a consistent improvement. The experiments changed
multiple conditions and cannot isolate a single cause.
