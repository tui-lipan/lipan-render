//! A resolved patch. Absent channels inherit the destination, including its background owner.
use std::sync::Arc;

pub use TerminalColor as Color;

/// A resolved cell color. Reset selects the terminal default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TerminalColor {
    /// The host's default foreground or background.
    #[default]
    Reset,
    /// Black.
    Black,
    /// Red.
    Red,
    /// Green.
    Green,
    /// Yellow.
    Yellow,
    /// Blue.
    Blue,
    /// Magenta.
    Magenta,
    /// Cyan.
    Cyan,
    /// Gray.
    Gray,
    /// Dark gray.
    DarkGray,
    /// Light red.
    LightRed,
    /// Light green.
    LightGreen,
    /// Light yellow.
    LightYellow,
    /// Light blue.
    LightBlue,
    /// Light magenta.
    LightMagenta,
    /// Light cyan.
    LightCyan,
    /// White.
    White,
    /// A 24-bit color.
    Rgb(u8, u8, u8),
    /// An entry of the host's 256-color palette.
    Indexed(u8),
}

/// Shape of an underline, as `SGR 4:n` selects it.
///
/// Widgets draw [`Self::Single`]; a terminal pane keeps what its program asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnderlineStyle {
    /// One straight line (`SGR 4`).
    Single,
    /// Two straight lines (`SGR 4:2`).
    Double,
    /// A wavy line (`SGR 4:3`).
    Curly,
    /// A dotted line (`SGR 4:4`).
    Dotted,
    /// A dashed line (`SGR 4:5`).
    Dashed,
}

impl UnderlineStyle {
    /// The `SGR 4:n` sub-parameter, or `None` for plain `SGR 4`.
    #[inline]
    pub fn sgr_subparam(self) -> Option<u8> {
        match self {
            Self::Single => None,
            Self::Double => Some(2),
            Self::Curly => Some(3),
            Self::Dotted => Some(4),
            Self::Dashed => Some(5),
        }
    }
}

/// A link target scoped to a producer, such as a terminal pane.
/// The URI is untrusted data. The caller decides which targets to open.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Hyperlink {
    scope: u64,
    uri: Arc<str>,
}

impl Hyperlink {
    /// Distinct scopes prevent adjacent panes from forming one link.
    #[inline]
    pub fn new(scope: u64, uri: Arc<str>) -> Self {
        Self { scope, uri }
    }

    /// The original destination.
    #[inline]
    pub fn uri(&self) -> &str {
        &self.uri
    }
}

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Modifier: u16 {
        const BOLD = 1;
        const DIM = 1 << 1;
        const ITALIC = 1 << 2;
        const UNDERLINED = 1 << 3;
        const SLOW_BLINK = 1 << 4;
        const RAPID_BLINK = 1 << 5;
        const REVERSED = 1 << 6;
        const HIDDEN = 1 << 7;
        const CROSSED_OUT = 1 << 8;
    }
}

/// A patch applied to a cell. An absent color inherits the existing value.
/// Use [TerminalColor::Reset] to select the destination's default color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    /// The resolved background still contains the destination's paint.
    pub blends_background: bool,
    pub underline_color: Option<Color>,
    pub add_modifier: Modifier,
    pub sub_modifier: Modifier,
}

impl Style {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }
    #[inline]
    pub fn fg(mut self, color: Color) -> Self {
        self.fg = Some(color);
        self
    }
    #[inline]
    pub fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self.blends_background = false;
        self
    }
    #[inline]
    pub fn underline_color(mut self, color: Color) -> Self {
        self.underline_color = Some(color);
        self
    }
    #[inline]
    pub fn add_modifier(mut self, bits: Modifier) -> Self {
        self.sub_modifier.remove(bits);
        self.add_modifier.insert(bits);
        self
    }
    #[inline]
    pub fn remove_modifier(mut self, bits: Modifier) -> Self {
        self.add_modifier.remove(bits);
        self.sub_modifier.insert(bits);
        self
    }
    #[inline]
    pub fn patch(self, other: Self) -> Self {
        Self {
            fg: other.fg.or(self.fg),
            bg: other.bg.or(self.bg),
            blends_background: if other.bg.is_some() {
                other.blends_background
            } else {
                self.blends_background
            },
            underline_color: other.underline_color.or(self.underline_color),
            ..self
                .add_modifier(other.add_modifier)
                .remove_modifier(other.sub_modifier)
        }
    }
}
