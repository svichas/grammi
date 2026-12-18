//! Built-in dark palette and color resolution. Real themes come in M2.

use iced::Color;
use myterm_core::alacritty_terminal::term::color::Colors;
use myterm_core::alacritty_terminal::vte::ansi::{self, NamedColor, Rgb};

const BACKGROUND: u32 = 0x1e1f22;
const FOREGROUND: u32 = 0xcdd0d6;
/// ANSI 0–15: black, red, green, yellow, blue, magenta, cyan, white.
const ANSI: [u32; 16] = [
    0x2b2d30, 0xe5676b, 0x8fbf7f, 0xe2c08d, 0x6ea8e0, 0xc392d8, 0x5fb8c2, 0xc9ccd3, // normal
    0x6f737a, 0xf28b8e, 0xa8d69b, 0xf0d3a6, 0x93beff, 0xd7aef0, 0x82d2db, 0xf0f2f5, // bright
];

/// The color to draw: what the program set with OSC 4/10/11/12 first, then the theme.
pub fn resolve(color: ansi::Color, colors: &Colors) -> Color {
    let rgb = match color {
        ansi::Color::Spec(rgb) => rgb,
        ansi::Color::Indexed(i) => colors[i as usize].unwrap_or_else(|| indexed(i)),
        ansi::Color::Named(name) => colors[name].unwrap_or_else(|| match name as usize {
            i @ 0..16 => hex(ANSI[i]),
            // DimBlack..DimWhite: the DIM flag does the dimming when drawing.
            i @ 259..267 => hex(ANSI[i - 259]),
            _ if name == NamedColor::Background => hex(BACKGROUND),
            _ => hex(FOREGROUND),
        }),
    };
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

/// xterm's 256-color table: the palette, a 6×6×6 cube, then a 24-step gray ramp.
fn indexed(i: u8) -> Rgb {
    match i {
        0..16 => hex(ANSI[i as usize]),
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

    fn rgb8(c: Color) -> [u8; 3] {
        let [r, g, b, _] = c.into_rgba8();
        [r, g, b]
    }

    #[test]
    fn truecolor_passes_through() {
        let c = ansi::Color::Spec(Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(rgb8(resolve(c, &Colors::default())), [1, 2, 3]);
    }

    #[test]
    fn indexed_follows_xterm() {
        let at = |i| rgb8(resolve(ansi::Color::Indexed(i), &Colors::default()));
        assert_eq!(at(1), [0xe5, 0x67, 0x6b]);
        assert_eq!(at(16), [0, 0, 0]);
        assert_eq!(at(21), [0, 0, 255]);
        assert_eq!(at(196), [255, 0, 0]);
        assert_eq!(at(231), [255, 255, 255]);
        assert_eq!(at(232), [8, 8, 8]);
        assert_eq!(at(255), [238, 238, 238]);
    }

    #[test]
    fn named_uses_theme_unless_the_program_overrides_it() {
        let mut colors = Colors::default();
        let bg = ansi::Color::Named(NamedColor::Background);
        assert_eq!(rgb8(resolve(bg, &colors)), [0x1e, 0x1f, 0x22]);
        let red = ansi::Color::Named(NamedColor::Red);
        assert_eq!(
            rgb8(resolve(red, &colors)),
            rgb8(resolve(ansi::Color::Indexed(1), &colors))
        );
        colors[NamedColor::Background] = Some(Rgb { r: 9, g: 9, b: 9 });
        colors[1] = Some(Rgb { r: 7, g: 7, b: 7 });
        assert_eq!(rgb8(resolve(bg, &colors)), [9, 9, 9]);
        assert_eq!(rgb8(resolve(ansi::Color::Indexed(1), &colors)), [7, 7, 7]);
    }
}
