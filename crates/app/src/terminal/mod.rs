//! The terminal widget: draws a [`Snapshot`] (`render`) and turns input
//! (`input`) and size changes into [`Message`]s.

mod colors;
mod input;
mod keys;
mod mouse_report;
mod render;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, mouse, window};
use myterm_core::{PaneSize, Snapshot};

pub use colors::resolve as color;
pub use keys::{alternate_scroll, encode_named};

use crate::{Message, Settings};

pub struct View<'a> {
    snapshot: &'a Snapshot,
    /// The pane's current size; when the layout needs another, it sends [`Message::Resize`].
    size: PaneSize,
    /// Window scale factor, for the cell size in physical pixels.
    scale: f32,
    /// The window has keyboard focus.
    focused: bool,
    settings: Settings,
}

impl<'a> View<'a> {
    pub fn new(
        snapshot: &'a Snapshot,
        size: PaneSize,
        scale: f32,
        focused: bool,
        settings: Settings,
    ) -> Self {
        Self {
            snapshot,
            size,
            scale,
            focused,
            settings,
        }
    }
}

/// Widget state: one cell in logical pixels, measured once from the font, and input state.
struct State {
    cell: Size,
    input: input::State,
}

impl Widget<Message, Theme, Renderer> for View<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            cell: render::measure_cell(),
            input: input::State::default(),
        })
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let size = grid_size(layout.bounds().size(), state.cell, self.scale);
        if size != self.size {
            shell.publish(Message::Resize(size));
        }
        match event {
            Event::Window(window::Event::Rescaled(scale)) => shell.publish(Message::Scale(*scale)),
            Event::Window(window::Event::Focused) => shell.publish(Message::Focused(true)),
            Event::Window(window::Event::Unfocused) => shell.publish(Message::Focused(false)),
            _ => {}
        }
        let cell = state.cell;
        input::update(
            &mut state.input,
            self.snapshot,
            self.settings,
            event,
            layout,
            cursor,
            cell,
            shell,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        input::mouse_interaction(self.snapshot, layout, cursor)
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
        let state = tree.state.downcast_ref::<State>();
        render::draw(
            renderer,
            layout.bounds(),
            state.cell,
            self.snapshot,
            self.focused,
        );
    }
}

impl<'a> From<View<'a>> for Element<'a, Message> {
    fn from(view: View<'a>) -> Self {
        Element::new(view)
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
