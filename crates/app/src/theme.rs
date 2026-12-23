//! Color themes: the built-in dark and light themes, `auto` (following macOS appearance)
//! and user theme files (the format is in `assets/themes/gruvbox-dark.toml`).

use std::path::Path;

use grammi_core::alacritty_terminal::vte::ansi::Rgb;
use iced::theme::Mode;
use serde::Deserialize;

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
    /// The built-in dark theme: the M1 palette, which already met the contrast floors.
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

impl Theme {
    /// The built-in light theme: the dark theme's hues, deep enough to read on a light
    /// background. Bright colors are lighter than normal ones, as on the dark side.
    fn light() -> Self {
        let ansi = [
            0x2b2d30, 0xad3139, 0x276c21, 0x905a00, 0x0060af, 0x86439b, 0x046977,
            0xdfe1e5, // normal
            0x7d8189, 0xd22d3d, 0x2c8013, 0x946901, 0x006fd2, 0xa049bf, 0x047c80,
            0xffffff, // bright
        ];
        Self {
            foreground: hex(0x2b2d30),
            background: hex(0xf7f8fa),
            cursor: hex(0x2b2d30),
            ansi: ansi.map(hex),
        }
    }
}

/// The theme `name` picks: `auto` follows the system `mode`, `dark` and `light` are built in,
/// and any other name is a file in `dir` (`<dir>/<name>.toml`).
pub fn select(name: &str, mode: Mode, dir: &Path) -> Result<Theme, String> {
    match (name, mode) {
        ("light", _) | ("auto", Mode::Light) => Ok(Theme::light()),
        ("dark" | "auto", _) => Ok(Theme::default()),
        _ => load(&dir.join(format!("{name}.toml"))),
    }
}

/// A theme file. `cursor` defaults to the foreground; every other key is required.
#[derive(Deserialize)]
struct File {
    foreground: HexColor,
    background: HexColor,
    cursor: Option<HexColor>,
    normal: Ansi,
    bright: Ansi,
}

#[derive(Deserialize)]
struct Ansi {
    black: HexColor,
    red: HexColor,
    green: HexColor,
    yellow: HexColor,
    blue: HexColor,
    magenta: HexColor,
    cyan: HexColor,
    white: HexColor,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
struct HexColor(Rgb);

impl TryFrom<String> for HexColor {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        // vte's parser also takes Alacritty's `0xrrggbb`.
        s.parse()
            .map(HexColor)
            .map_err(|()| format!("`{s}` is not a `#rrggbb` color"))
    }
}

/// The theme file at `path`. Errors are one line that starts with the path, for the error bar.
fn load(path: &Path) -> Result<Theme, String> {
    std::fs::read_to_string(path)
        .map_err(|err| err.to_string())
        .and_then(|text| parse(&text))
        .map_err(|err| format!("{}: {err}", path.display()))
}

fn parse(text: &str) -> Result<Theme, String> {
    let file: File = toml::from_str(text).map_err(|err| match err.span() {
        Some(span) => {
            let line = text.as_bytes()[..span.start]
                .iter()
                .filter(|&&b| b == b'\n');
            format!("line {}: {}", line.count() + 1, err.message())
        }
        None => err.message().to_owned(),
    })?;
    let (n, b) = (file.normal, file.bright);
    #[rustfmt::skip]
    let ansi = [
        n.black, n.red, n.green, n.yellow, n.blue, n.magenta, n.cyan, n.white,
        b.black, b.red, b.green, b.yellow, b.blue, b.magenta, b.cyan, b.white,
    ];
    Ok(Theme {
        foreground: file.foreground.0,
        background: file.background.0,
        cursor: file.cursor.unwrap_or(file.foreground).0,
        ansi: ansi.map(|color| color.0),
    })
}

const fn hex(v: u32) -> Rgb {
    Rgb {
        r: (v >> 16) as u8,
        g: (v >> 8) as u8,
        b: v as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Paint;

    /// WCAG 2 contrast ratio, 1 to 21.
    fn contrast(a: Rgb, b: Rgb) -> f32 {
        let luminance = |c: Rgb| {
            let linear = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Floors against the theme's own background, from WCAG 2: body text 7 (AAA); every
    /// ANSI color 4.5 (AA), and the cursor too, since a block cursor's glyph takes the
    /// background color; bright black 3 (AA for large text and UI parts) and below the
    /// foreground, because autosuggestions and comments use it as a quieter gray.
    /// Exempt: colors meant to match the background, black on dark and white and bright
    /// white on light.
    #[test]
    fn built_in_themes_are_readable() {
        for (name, theme, exempt) in [
            ("dark", Theme::default(), &[0][..]),
            ("light", Theme::light(), &[7, 15][..]),
        ] {
            let on_bg = |color| contrast(color, theme.background);
            assert!(on_bg(theme.foreground) >= 7.0, "{name} foreground");
            assert!(on_bg(theme.cursor) >= 4.5, "{name} cursor");
            for (i, &color) in theme.ansi.iter().enumerate() {
                let floor = if i == 8 { 3.0 } else { 4.5 };
                if !exempt.contains(&i) {
                    assert!(on_bg(color) >= floor, "{name} color {i}: {}", on_bg(color));
                }
            }
            assert!(
                on_bg(theme.ansi[8]) < on_bg(theme.foreground),
                "{name} color 8"
            );
            // The app's own hints, and the names of the tabs that are not in front.
            let paint = Paint::new(&theme);
            let solid = |color: iced::Color| {
                let [r, g, b, _] = color.into_rgba8();
                Rgb { r, g, b }
            };
            for surface in [paint.bar, paint.panel, paint.field] {
                let quiet = contrast(solid(paint.quiet), solid(surface));
                assert!(quiet >= 4.5, "{name} quiet text: {quiet}");
            }
        }
    }

    #[test]
    fn auto_follows_the_system() {
        let dir = Path::new("unused");
        let pick = |name, mode| select(name, mode, dir).unwrap();
        assert_eq!(pick("auto", Mode::Light), Theme::light());
        assert_eq!(pick("auto", Mode::Dark), Theme::default());
        assert_eq!(pick("auto", Mode::None), Theme::default());
        assert_eq!(pick("dark", Mode::Light), Theme::default());
        assert_eq!(pick("light", Mode::Dark), Theme::light());
    }

    #[test]
    fn user_themes_are_files() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
        let gruvbox = select("gruvbox-dark", Mode::Light, &dir).unwrap();
        assert_eq!(gruvbox.background, hex(0x282828));
        assert_eq!(gruvbox.ansi[1], hex(0xcc241d));
        assert_eq!(gruvbox.ansi[15], hex(0xebdbb2));
        assert_eq!(gruvbox.cursor, gruvbox.foreground);

        let err = select("missing", Mode::None, &dir).unwrap_err();
        let path = dir.join("missing.toml");
        assert!(err.starts_with(&format!("{}: ", path.display())), "{err}");
        assert!(!err.contains('\n'));
    }

    #[test]
    fn theme_files_report_what_is_wrong() {
        let good = include_str!("../../../assets/themes/gruvbox-dark.toml");
        let with_cursor = good.replace("\n[normal]\n", "\ncursor = \"#00FF80\"\n[normal]\n");
        assert_eq!(parse(&with_cursor).unwrap().cursor, hex(0x00ff80));

        let missing = good.replace("cyan = \"#8ec07c\"\n", "");
        let err = parse(&missing).unwrap_err();
        assert!(err.ends_with("missing field `cyan`"), "{err}");
        let line = good.lines().position(|line| line == "[bright]").unwrap() + 1;
        assert!(err.starts_with(&format!("line {line}: ")), "{err}");

        for bad in ["#cc241", "cc241d", "#cc241g", "red"] {
            let err = parse(&good.replace("#cc241d", bad)).unwrap_err();
            assert!(
                err.contains(&format!("`{bad}` is not a `#rrggbb` color")),
                "{err}"
            );
            assert!(err.starts_with("line "), "{err}");
        }
    }
}
