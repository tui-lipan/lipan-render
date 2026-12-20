# Origin

The cell grid, painting pass, geometry, styles and text retain the filtered
MPL-2.0 history of [tui-lipan](https://github.com/tui-lipan/tui-lipan/tree/1ee3f1db80283028d7eadb2cf4cb286104a2d729/src/render).
Filtering changes commit IDs. Logical damage, color, underline, link and
width helpers originated in that revision's presentation, style, capture,
host and utility modules. See the upstream history for earlier authorship.
The replay example uses lipan-vt under MPL-2.0 as a development dependency.

The changed-cell iterator, output run scanner and SGR helpers were adapted
from the same revision's terminal backend and style module. The optional
live example uses lipan-pty (MIT OR Apache-2.0). The core uses bitflags,
unicode-width and unicode-segmentation. See Cargo.lock for pinned versions.
