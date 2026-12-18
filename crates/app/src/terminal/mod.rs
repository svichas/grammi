//! The terminal widget: draws a [`Snapshot`] and turns key presses and size
//! changes into [`Message`]s.
//!
//! It draws with `fill_quad` / `fill_text` instead of a `canvas::Cache`. Nearly
//! every redraw follows a snapshot change (output, or the echo of a key), so a
//! whole-screen cache would be rebuilt almost every frame for nothing. Drawing
//! directly skips path tessellation (quads are instanced) and still reuses work
//! across frames: the text pipeline caches shaped text by content and font.

mod colors;
mod keys;

use std::ops::Range;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::font::{Style, Weight};
use iced::{Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size};
use iced::{Theme, keyboard, mouse, window};
use myterm_core::alacritty_terminal::term::cell::Flags;
use myterm_core::alacritty_terminal::vte::ansi::{self, CursorShape, NamedColor};
use myterm_core::{PaneSize, Snapshot};

pub use colors::resolve as color;

use crate::Message;

// shortcut: fixed font, size and line height; bundled JetBrains Mono, config and zoom come in M2.
const FONT: Font = Font::with_name("Menlo");
const FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 1.2;

pub struct View<'a> {
    snapshot: &'a Snapshot,
    /// The pane's current size; when the layout needs another, it sends [`Message::Resize`].
    size: PaneSize,
    /// Window scale factor, for the cell size in physical pixels.
    scale: f32,
}

impl<'a> View<'a> {
    pub fn new(snapshot: &'a Snapshot, size: PaneSize, scale: f32) -> Self {
        Self {
            snapshot,
            size,
            scale,
        }
    }
}

/// Widget state: one cell in logical pixels, measured once from the font.
struct CellSize(Size);

impl Widget<Message, Theme, Renderer> for View<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<CellSize>()
    }

    fn state(&self) -> tree::State {
        let m = <Renderer as text::Renderer>::Paragraph::with_text(text("m", FONT));
        tree::State::new(CellSize(m.min_bounds()))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let CellSize(cell) = tree.state.downcast_ref();
        let size = grid_size(layout.bounds().size(), *cell, self.scale);
        if size != self.size {
            shell.publish(Message::Resize(size));
        }
        match event {
            // shortcut: the only pane always has focus; track focus per pane with splits in M4.
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                text,
                ..
            }) => {
                let mode = self.snapshot.mode;
                if let Some(bytes) = keys::encode(key, *modifiers, text.as_deref(), mode) {
                    shell.publish(Message::Input(bytes));
                    shell.capture_event();
                }
            }
            Event::Window(window::Event::Rescaled(scale)) => shell.publish(Message::Scale(*scale)),
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let CellSize(cell) = tree.state.downcast_ref();
        let bounds = layout.bounds();
        let colors = &self.snapshot.colors;
        let named = |name| color(ansi::Color::Named(name), colors);
        let (default_bg, cursor_color) = (named(NamedColor::Background), named(NamedColor::Cursor));
        // shortcut: every visible cursor shape draws as a block; add beam/underline when programs or config need them.
        let cursor = self
            .snapshot
            .cursor
            .filter(|c| c.shape != CursorShape::Hidden);
        let fill = |renderer: &mut Renderer, cols: Range<usize>, y: f32, color: Color| {
            let x = bounds.x + cols.start as f32 * cell.width;
            let size = Size::new(cols.len() as f32 * cell.width, cell.height);
            let quad = Quad {
                bounds: Rectangle::new(Point::new(x, y), size),
                ..Quad::default()
            };
            renderer.fill_quad(quad, color);
        };

        for (row, cells) in self.snapshot.rows.iter().enumerate() {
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

                let skip =
                    Flags::HIDDEN | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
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
}

impl<'a> From<View<'a>> for Element<'a, Message> {
    fn from(view: View<'a>) -> Self {
        Element::new(view)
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

/// The whole cells that fit in `bounds` (logical pixels), and one cell in physical pixels.
fn grid_size(bounds: Size, cell: Size, scale: f32) -> PaneSize {
    PaneSize {
        cols: (bounds.width / cell.width).max(2.0) as u16,
        rows: (bounds.height / cell.height).max(1.0) as u16,
        cell_width: (cell.width * scale).round() as u16,
        cell_height: (cell.height * scale).round() as u16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_size_counts_whole_cells() {
        let cell = Size::new(8.4, 16.8);
        let size = grid_size(Size::new(876.0, 532.0), cell, 2.0);
        let expected = PaneSize {
            cols: 104,
            rows: 31,
            cell_width: 17,
            cell_height: 34,
        };
        assert_eq!(size, expected);
    }

    #[test]
    fn grid_size_never_collapses() {
        let size = grid_size(Size::new(0.0, -5.0), Size::new(8.4, 16.8), 1.0);
        assert_eq!(
            size,
            PaneSize {
                cols: 2,
                rows: 1,
                cell_width: 8,
                cell_height: 17
            }
        );
    }
}
