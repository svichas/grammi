//! Color themes. M2 adds the tuned built-in dark and light themes, `auto`
//! (following macOS appearance) and user theme files.

use std::path::Path;

use iced::theme::Mode;
use myterm_core::alacritty_terminal::vte::ansi::Rgb;

/// A theme's colors. Program-set colors (OSC 4/10/11/12) win over these.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// ANSI 0–15: black, red, green, yellow, blue, magenta, cyan, white, then the bright ones.
    pub ansi: [Rgb; 16],
}

impl Default for Theme {
    /// The M1 dark palette.
    fn default() -> Self {
        let ansi = [
            0x2b2d30, 0xe5676b, 0x8fbf7f, 0xe2c08d, 0x6ea8e0, 0xc392d8, 0x5fb8c2,
            0xc9ccd3, // normal
            0x6f737a, 0xf28b8e, 0xa8d69b, 0xf0d3a6, 0x93beff, 0xd7aef0, 0x82d2db,
            0xf0f2f5, // bright
        ];
        Self {
            foreground: hex(0xcdd0d6),
            background: hex(0x1e1f22),
            cursor: hex(0xcdd0d6),
            ansi: ansi.map(hex),
        }
    }
}

/// The theme `name` picks: `auto` follows the system `mode`, `dark` and `light` are built in,
/// and any other name is a file in `dir` (`<dir>/<name>.toml`).
// shortcut: stub, always the M1 palette; the themes task fills it in.
pub fn select(_name: &str, _mode: Mode, _dir: &Path) -> Result<Theme, String> {
    Ok(Theme::default())
}

const fn hex(v: u32) -> Rgb {
    Rgb {
        r: (v >> 16) as u8,
        g: (v >> 8) as u8,
        b: v as u8,
    }
}
