# lipan-render

This Rust 1.96+ library paints Unicode cell grids, tracks damage and writes ANSI
to a caller's writer. Hosts own layout, terminal policy, PTY I/O and retries.
Keep `lipan-vt` and `lipan-pty` as development dependencies. [CI](.github/workflows/ci.yml)
checks the normal dependency tree, and [the crate root](src/lib.rs) forbids unsafe code.

## Renderer changes

- A recycled paint target can be two frames old. Even if its contents match
  the new paint, compute damage and output against the last presented frame.
- Check both logical damage and visible output when changing cell equality.
  A link-only edit damages the row even when `write_ansi` emits nothing.
- Cached ASCII can contain control bytes. Preserve filtering when a fast path
  bypasses individual glyphs. Keep links and graphics commands out of `write_ansi`.

## Checks

Run `cargo test --locked` and `cargo test --locked --all-features` for renderer changes.
Run [differential qualification](.agents/instructions/testing.md#differential-qualification)
separately. To check a single label regression, run
`cargo test --locked --test recycled rejected_labels_leave_the_row_available_for_layout -- --exact`.

## Read before editing

Before editing a file, read every `AGENTS.md` between the repository root and that file.

| When changing | Read |
| --- | --- |
| Rendering behavior or tests | [Renderer design](docs/design.md) and [regression checks](.agents/instructions/testing.md) |
| Public API or usage examples | [README](README.md), [crate docs](src/lib.rs) and [replay example](examples/replay.rs) |
| Performance or benchmarks | [Benchmark harnesses](benches/README.md) and [processor comparisons](docs/processors.md). The comparison driver builds committed HEAD, excluding local edits. |
| Dependencies or crate version | Check both [Cargo.lock](Cargo.lock) and [qualification/Cargo.lock](qualification/Cargo.lock). |
| Packaging or releases | [Release steps](CONTRIBUTING.md#release) and [release workflow](.github/workflows/release.yml). Pushing a version tag can publish the crate. |

## Completion

- Report which paths you checked, what passed and what remains unverified.
- Follow [CONTRIBUTING.md](CONTRIBUTING.md) for commit format and DCO sign-off.
  Update stale instructions, skills and references in the same commit as the change
  that invalidates them.
- Treat these instructions as defaults. If one conflicts with the task, explain
  the conflict and ask how to proceed.
