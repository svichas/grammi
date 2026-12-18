//! Drawing a [`Snapshot`].
//!
//! It draws with `fill_quad` / `fill_text` instead of a `canvas::Cache`. Nearly
//! every redraw follows a snapshot change (output, or the echo of a key), so a
//! whole-screen cache would be rebuilt almost every frame for nothing. Drawing
//! directly skips path tessellation (quads are instanced) and still reuses work
//! across frames: the text pipeline caches shaped text by content and font.

use std::ops::Range;

use iced::advanced::renderer::{Quad, Renderer as _};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::alignment::Vertical;
use iced::font::{Style, Weight};
use iced::{Color, Font, Pixels, Point, Rectangle, Renderer, Size};
use myterm_core::Snapshot;
use myterm_core::alacritty_terminal::term::cell::Flags;
use myterm_core::alacritty_terminal::vte::ansi::{self, CursorShape, NamedColor};

use super::color;

// shortcut: fixed font, size and line height; bundled JetBrains Mono, config and zoom come in M2.
const FONT: Font = Font::with_name("Menlo");
const FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 1.2;

/// One cell in logical pixels, measured from the font.
pub fn measure_cell() -> Size {
    <Renderer as text::Renderer>::Paragraph::with_text(text("m", FONT)).min_bounds()
}

/// Draw `snapshot` into `bounds`, one `cell` per grid cell. `focused`: the window has focus.
pub fn draw(
    renderer: &mut Renderer,
    bounds: Rectangle,
    cell: Size,
    snapshot: &Snapshot,
    _focused: bool,
) {
    let colors = &snapshot.colors;
    let named = |name| color(ansi::Color::Named(name), colors);
    let (default_bg, cursor_color) = (named(NamedColor::Background), named(NamedColor::Cursor));
    // shortcut: every visible cursor shape draws as a block; add beam/underline when programs or config need them.
    let cursor = snapshot.cursor.filter(|c| c.shape != CursorShape::Hidden);
    let fill = |renderer: &mut Renderer, cols: Range<usize>, y: f32, color: Color| {
        let x = bounds.x + cols.start as f32 * cell.width;
        let size = Size::new(cols.len() as f32 * cell.width, cell.height);
        let quad = Quad {
            bounds: Rectangle::new(Point::new(x, y), size),
            ..Quad::default()
        };
        renderer.fill_quad(quad, color);
    };

    for (row, cells) in snapshot.rows.iter().enumerate() {
        let y = bounds.y + row as f32 * cell.height;
        // Background run not drawn yet: first column and color.
        let mut run: Option<(usize, Color)> = None;
        for (col, c) in cells.iter().enumerate() {
            let (mut fg, mut bg) = (color(c.fg, colors), color(c.bg, colors));
            if c.flags.contains(Flags::INVERSE) {
                (fg, bg) = (bg, fg);
            }
            if cursor.is_some_and(|k| (k.row, k.col) == (row, col)) {
                (fg, bg) = (bg, cursor_color);
            }
            let bg = (bg != default_bg).then_some(bg);
            if run.map(|(_, color)| color) != bg {
                if let Some((start, color)) = run {
                    fill(renderer, start..col, y, color);
                }
                run = bg.map(|color| (col, color));
            }

            let skip = Flags::HIDDEN | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            // alacritty keeps a literal '\t' where a tab started, so copies keep the tab.
            if c.c == ' ' || c.c == '\t' || c.flags.intersects(skip) {
                continue;
            }
            let mut content = c.c.to_string();
            content.extend(c.zerowidth().into_iter().flatten());
            let mut font = FONT;
            if c.flags.contains(Flags::BOLD) {
                font.weight = Weight::Bold;
            }
            if c.flags.contains(Flags::ITALIC) {
                font.style = Style::Italic;
            }
            if c.flags.contains(Flags::DIM) {
                fg = fg.scale_alpha(0.66);
            }
            // shortcut: one text item per cell; batch ASCII runs per row if M7 profiling shows text prep is hot.
            renderer.fill_text(
                text(content, font),
                Point::new(bounds.x + col as f32 * cell.width, y),
                fg,
                bounds,
            );
        }
        if let Some((start, color)) = run {
            fill(renderer, start..cells.len(), y, color);
        }
    }
}

/// Text for one cell. Unbounded: left/top-aligned text ignores bounds, and one
/// bounds value lets the text cache share a glyph's shaping across all cells.
fn text<T>(content: T, font: Font) -> text::Text<T> {
    text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(FONT_SIZE),
        line_height: LINE_HEIGHT.into(),
        font,
        align_x: text::Alignment::Left,
        align_y: Vertical::Top,
        shaping: text::Shaping::Auto,
        wrapping: text::Wrapping::None,
    }
}
