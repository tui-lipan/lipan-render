# Reusing complete Unicode labels

The [issue #2](https://github.com/tui-lipan/lipan-render/issues/2) experiment
found that `Frame::write_label_clipped` helped most when labels rarely changed.
On a simulated job list, the time to repaint 50 rows with five changes fell
from 25.03 µs to 3.98 µs. A host that already skips unchanged rows may see
little benefit. The existing `try_write_label` still lets the caller
choose wrapping or ellipsis when it declines a label.

## Complete paint time and memory

| 160×50 input | Before (µs) | With reuse (µs) | Paired change | Extra bytes per grid |
| --- | ---: | ---: | ---: | ---: |
| Unchanged emoji | 268.59 | 1.97 | −99.3% | 20,500 |
| Five emoji edits | 267.39 | 28.44 | −89.4% | 20,520 |
| Clip alternates between 160 and 158 | 267.37 | 260.23 | −2.7% | 20,500 |
| First byte changes on every emoji row | 267.18 | 261.09 | −2.2% | 20,500 |
| Five job status and counter edits | 25.03 | 3.98 | −84.1% | 2,235 |
| Same job list with ASCII/CJK icons | 2.41 | 2.44 | +1.6% | 0 |

The first four cases use the [original trace](README.md). Narrowing cuts
through the last emoji on every row. The next wider paint must recover it.
The job list uses padded labels with an icon, job ID, platform and progress.
Five icons change from ✓ to 🔧, shifting the following text one column.
The ASCII/CJK control already reused labels and was slightly slower here.
Neither the width changes nor the all-row edits yielded a meaningful reuse
benefit. These are synthetic inputs on one host.

In separate diagnostic builds we summed `row.label.capacity()` over
`Buffer::rows` after the last B paint in each grid. Both versions allocated
393,600 bytes per grid for 8,000 cells (48 bytes each), cached ASCII and
50 row records (32 bytes each). The table shows the difference in retained
string capacity. The baseline held 2,040 label bytes for the ASCII/CJK
control and zero for other cases. Narrowing clears the label but keeps
its allocation. Two buffers double these costs. This accounting excludes
allocator overhead, shared glyph payloads, input and ANSI storage.

## Checks and timing

The [driver](../../../benches/emoji.rs) alternates two buffers through
A,A,B,B. Each reused buffer sees the opposite input even when the displayed
frame stays unchanged. Timing starts before `Frame::fresh` and includes
background initialization, all label processing and the final deferred fill.
Input generation, comparison, encoding and display are outside the timer.

Every paint matched a fresh grid built with `Buffer::set_stringn` and its
exact ANSI bytes. We also compared cell dumps and ANSI streams between
builds for the initial frame, both unchanged frames and both transitions.
Sparse output was 122 bytes forward, 102 reverse and zero when unchanged.

[Process medians](reuse.csv) cover ten pairs, alternating which binary
ran first. Each process discarded 32 warmups and timed 200 paints per case.
Times above are medians of process medians. Percentages are medians of
the paired ratios minus one. Linux x86-64 7.3.10, Intel Core Ultra 5 338H,
CPU 4, powersave governor, Rust 1.96.1. The baseline is
[df329f1](https://github.com/tui-lipan/lipan-render/tree/df329f1) with
the same driver. The candidate uses the whole-row reuse described in the
[design notes](../../design.md#clipped-unicode-labels).

## Reproduce

From the repository root on Linux, choose an available CPU. The driver
uses the previous try-and-clip sequence when built against the baseline.

```bash
set -eo pipefail
out=$(mktemp -d)
mkdir "$out/base"
git archive df329f1 | tar -xf - -C "$out/base"
cp benches/emoji.rs "$out/base/benches/"
build_emoji() {
    cargo build --locked --release --bench emoji --message-format json |
        python3 -c 'import json,sys; print([e["executable"] for e in map(json.loads,sys.stdin) if e.get("executable")][0])'
}
(cd "$out/base" && build_emoji) > "$out/base.path"
build_emoji > "$out/new.path"
echo 'pair,version,case,median_paint_ns' > "$out/pairs.csv"
for i in {1..10}; do
    order="base new"
    if (( i % 2 == 0 )); then order="new base"; fi
    for version in $order; do
        taskset -c 4 "$(cat "$out/$version.path")" --reuse |
            awk -v prefix="$i,$version," 'NR>1 {print prefix $0}' >> "$out/pairs.csv"
    done
done
```
