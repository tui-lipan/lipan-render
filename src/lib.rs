//! Paint a logical grid of terminal cells and compare it with a previous frame.
//! The caller owns the buffers, input stream, presentation and retry policy.
//!
//! Start with [Buffer::empty], [Buffer::set_string] and [write_ansi].
//! Use [Frame::fresh] to reuse old storage during a complete paint.
//! [Buffer::row_damage] compares logical cells including link and width
//! metadata. A custom [output::Presenter] can consume terminal changes.
//! The optional `graphics` feature adds host-managed placement instructions.
//! It does not interpret images or transmit graphics through [write_ansi].
//!
//! ```
//! use lipan_render::{Buffer, Rect, Style, TerminalColor};
//!
//! let mut grid = Buffer::empty(Rect::new(0, 0, 20, 2));
//! let before = grid.clone();
//! grid.set_string(0, 0, "東京", Style::new().fg(TerminalColor::Green));
//! assert_eq!(grid.row_damage(&before, 0), Some(0..4));
//! assert_eq!(grid.row_damage(&before, 1), None);
//! ```
#![forbid(unsafe_code)]

mod ansi;
pub mod buffer;
pub mod damage;
mod frame;
pub mod layout;
pub mod output;
pub mod sgr;
pub mod style;
pub mod text;

pub use ansi::write_ansi;
pub use buffer::{Buffer, Cell};
pub use frame::{Frame, Widget};
pub use layout::{Alignment, Position, Rect, Size};
pub use style::{Hyperlink, Modifier, Style, TerminalColor, UnderlineStyle};
pub use text::{Line, Span, Text};
