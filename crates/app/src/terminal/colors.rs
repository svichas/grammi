//! Color resolution: what the program set first, then the theme.

use iced::Color;
use myterm_core::alacritty_terminal::term::color::Colors;
use myterm_core::alacritty_terminal::vte::ansi::{self, NamedColor, Rgb};

use crate::theme::Theme;

/// Alacritty's dim factor: dim text keeps about 2/3 of its distance from the background.
const DIM: f32 = 0.66;

impl Theme {
    /// The theme's 256 indexed colors, foreground, background and cursor, for answering
    /// OSC 4/10/11/12 queries.
    #[allow(dead_code)] // main.rs passes it to `Terminal::set_palette`
    pub fn colors(&self) -> Colors {
        let mut colors = Colors::default();
        for i in 0..=NamedColor::Cursor as usize {
            colors[i] = Some(palette(i, &Colors::default(), self));
        }
        colors
    }
}

/// The color to draw: what the program set with OSC 4/10/11/12 first, then the theme.
pub fn resolve(color: ansi::Color, colors: &Colors, theme: &Theme) -> Color {
    to_color(rgb(color, colors, theme))
}

/// A cell's text color. Dim text fades toward the background, as in kitty and iTerm2, so
/// it is fainter on a light theme too; Alacritty darkens it, which reads as bolder there.
pub fn foreground(color: ansi::Color, dim: bool, colors: &Colors, theme: &Theme) -> Color {
    let rgb = rgb(color, colors, theme);
    to_color(if dim { faint(rgb, colors, theme) } else { rgb })
}

fn rgb(color: ansi::Color, colors: &Colors, theme: &Theme) -> Rgb {
    match color {
        ansi::Color::Spec(rgb) => rgb,
        ansi::Color::Indexed(i) => palette(i.into(), colors, theme),
        ansi::Color::Named(name) => palette(name as usize, colors, theme),
    }
}

/// `rgb` a third of the way to the background, the program's (OSC 11) included.
// shortcut: fades toward the default background, not the cell's; pass the cell's background
// in if dim text on colored backgrounds looks wrong.
fn faint(rgb: Rgb, colors: &Colors, theme: &Theme) -> Rgb {
    let bg = palette(NamedColor::Background as usize, colors, theme);
    let mix = |c: u8, bg: u8| (f32::from(bg) + (f32::from(c) - f32::from(bg)) * DIM) as u8;
    Rgb {
        r: mix(rgb.r, bg.r),
        g: mix(rgb.g, bg.g),
        b: mix(rgb.b, bg.b),
    }
}

/// Entry `i` of the 269-color table, numbered like `NamedColor`: the color the program
/// set, else the theme's.
fn palette(i: usize, colors: &Colors, theme: &Theme) -> Rgb {
    const FG: usize = NamedColor::Foreground as usize;
    const BG: usize = NamedColor::Background as usize;
    const CURSOR: usize = NamedColor::Cursor as usize;
    const DIM_FG: usize = NamedColor::DimForeground as usize;
    colors[i].unwrap_or_else(|| match i {
        0..256 => indexed(i as u8, theme),
        FG => theme.foreground,
        BG => theme.background,
        CURSOR => theme.cursor,
        // DimBlack..=DimWhite and DimForeground: the color they dim, faded; overrides included.
        259..=266 => faint(palette(i - 259, colors, theme), colors, theme),
        DIM_FG => faint(palette(FG, colors, theme), colors, theme),
        // BrightForeground follows the foreground, OSC 10 included.
        _ => palette(FG, colors, theme),
    })
}

/// xterm's 256-color table: the palette, a 6×6×6 cube, then a 24-step gray ramp.
fn indexed(i: u8, theme: &Theme) -> Rgb {
    match i {
        0..16 => theme.ansi[i as usize],
        16..232 => {
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            let i = i - 16;
            Rgb {
                r: level(i / 36),
                g: level(i / 6 % 6),
                b: level(i % 6),
            }
        }
        _ => {
            let v = 8 + 10 * (i - 232);
            Rgb { r: v, g: v, b: v }
        }
    }
}

fn to_color(Rgb { r, g, b }: Rgb) -> Color {
    Color::from_rgb8(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb8(c: Color) -> [u8; 3] {
        let [r, g, b, _] = c.into_rgba8();
        [r, g, b]
    }

    fn named(name: NamedColor, colors: &Colors) -> [u8; 3] {
        rgb8(resolve(ansi::Color::Named(name), colors, &Theme::default()))
    }

    fn dim(color: ansi::Color, colors: &Colors) -> [u8; 3] {
        rgb8(foreground(color, true, colors, &Theme::default()))
    }

    #[test]
    fn truecolor_passes_through() {
        let c = ansi::Color::Spec(Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(
            rgb8(resolve(c, &Colors::default(), &Theme::default())),
            [1, 2, 3]
        );
        assert_eq!(
            rgb8(foreground(c, false, &Colors::default(), &Theme::default())),
            [1, 2, 3]
        );
    }

    #[test]
    fn indexed_follows_xterm() {
        let at = |i| {
            rgb8(resolve(
                ansi::Color::Indexed(i),
                &Colors::default(),
                &Theme::default(),
            ))
        };
        assert_eq!(at(1), [0xe5, 0x67, 0x6b]);
        assert_eq!(at(9), [0xf2, 0x8b, 0x8e]);
        assert_eq!(at(16), [0, 0, 0]);
        assert_eq!(at(21), [0, 0, 255]);
        assert_eq!(at(67), [95, 135, 175]);
        assert_eq!(at(196), [255, 0, 0]);
        assert_eq!(at(231), [255, 255, 255]);
        assert_eq!(at(232), [8, 8, 8]);
        assert_eq!(at(244), [128, 128, 128]);
        assert_eq!(at(255), [238, 238, 238]);
    }

    #[test]
    fn named_colors_match_their_indexes() {
        let colors = Colors::default();
        assert_eq!(named(NamedColor::Red, &colors), [0xe5, 0x67, 0x6b]);
        assert_eq!(named(NamedColor::BrightWhite, &colors), [0xf0, 0xf2, 0xf5]);
        assert_eq!(named(NamedColor::Foreground, &colors), [0xcd, 0xd0, 0xd6]);
        assert_eq!(named(NamedColor::Background, &colors), [0x1e, 0x1f, 0x22]);
        assert_eq!(named(NamedColor::Cursor, &colors), [0xcd, 0xd0, 0xd6]);
        assert_eq!(
            named(NamedColor::BrightForeground, &colors),
            [0xcd, 0xd0, 0xd6]
        );
        // A third of the way to the background, truncated like Alacritty's `Rgb * f32`.
        assert_eq!(named(NamedColor::DimRed, &colors), [161, 78, 82]);
        assert_eq!(named(NamedColor::DimForeground, &colors), [145, 147, 152]);
    }

    #[test]
    fn dim_fades_toward_the_background() {
        let colors = Colors::default();
        let dim_red = named(NamedColor::DimRed, &colors);
        assert_eq!(dim(ansi::Color::Named(NamedColor::Red), &colors), dim_red);
        assert_eq!(dim(ansi::Color::Indexed(1), &colors), dim_red);
        // Bright colors fade too, where Alacritty takes the normal ones.
        let dim_bright_red = dim(ansi::Color::Named(NamedColor::BrightRed), &colors);
        assert_eq!(dim_bright_red, [169, 102, 105]);
        assert_eq!(dim(ansi::Color::Indexed(9), &colors), dim_bright_red);
        assert_eq!(
            dim(ansi::Color::Named(NamedColor::Foreground), &colors),
            named(NamedColor::DimForeground, &colors)
        );
        assert_eq!(dim(ansi::Color::Indexed(196), &colors), [178, 10, 11]);
        let spec = ansi::Color::Spec(Rgb {
            r: 200,
            g: 100,
            b: 3,
        });
        assert_eq!(dim(spec, &colors), [142, 76, 13]);
        // On a light background dim text gets lighter, not darker.
        let gray = |v| Rgb { r: v, g: v, b: v };
        let light = Theme {
            foreground: gray(40),
            background: gray(250),
            ..Theme::default()
        };
        let fg = ansi::Color::Named(NamedColor::Foreground);
        assert_eq!(rgb8(foreground(fg, true, &colors, &light)), [111; 3]);
    }

    #[test]
    fn theme_colors_match_resolve() {
        let theme = Theme {
            cursor: Rgb { r: 1, g: 2, b: 3 },
            ..Theme::default()
        };
        let (table, none) = (theme.colors(), Colors::default());
        for i in [0, 7, 9, 15, 16, 100, 231, 232, 255] {
            let entry = table[usize::from(i)].map(|Rgb { r, g, b }| [r, g, b]);
            let drawn = resolve(ansi::Color::Indexed(i), &none, &theme);
            assert_eq!(entry, Some(rgb8(drawn)));
        }
        assert_eq!(table[NamedColor::Foreground], Some(theme.foreground));
        assert_eq!(table[NamedColor::Background], Some(theme.background));
        assert_eq!(table[NamedColor::Cursor], Some(theme.cursor));
        assert_eq!(table[NamedColor::DimRed], None);
    }

    #[test]
    fn program_colors_override_the_theme() {
        let mut colors = Colors::default();
        colors[NamedColor::Background] = Some(Rgb { r: 9, g: 9, b: 9 });
        colors[NamedColor::Foreground] = Some(Rgb {
            r: 30,
            g: 60,
            b: 90,
        });
        colors[1] = Some(Rgb { r: 3, g: 6, b: 9 });
        colors[100] = Some(Rgb { r: 7, g: 7, b: 7 });
        assert_eq!(named(NamedColor::Background, &colors), [9, 9, 9]);
        let theme = Theme::default();
        assert_eq!(
            rgb8(resolve(ansi::Color::Indexed(1), &colors, &theme)),
            [3, 6, 9]
        );
        assert_eq!(named(NamedColor::Red, &colors), [3, 6, 9]);
        assert_eq!(
            rgb8(resolve(ansi::Color::Indexed(100), &colors, &theme)),
            [7, 7, 7]
        );
        // Colors derived from the foreground and red follow their overrides; the cursor
        // keeps the theme's color until OSC 12 sets one.
        assert_eq!(named(NamedColor::Cursor, &colors), [0xcd, 0xd0, 0xd6]);
        assert_eq!(named(NamedColor::BrightForeground, &colors), [30, 60, 90]);
        assert_eq!(named(NamedColor::DimForeground, &colors), [22, 42, 62]);
        assert_eq!(named(NamedColor::DimRed, &colors), [5, 7, 9]);
        colors[NamedColor::Cursor] = Some(Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(named(NamedColor::Cursor, &colors), [1, 2, 3]);
    }
}
