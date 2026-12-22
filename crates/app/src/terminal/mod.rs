//! The terminal widget: draws a [`Snapshot`] (`render`) and turns input
//! (`input`) and size changes into [`Message`]s.

mod colors;
mod find;
mod input;
mod keys;
mod link;
mod mouse_report;
mod paste;
mod render;
mod select;

use std::sync::{Arc, OnceLock};

use grammi_core::{PaneSize, Snapshot};
use iced::advanced::graphics::text::cosmic_text::fontdb;
use iced::advanced::graphics::text::font_system;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::{Element, Event, Font, Length, Rectangle, Renderer, Size, Theme, mouse, window};

pub use colors::resolve as color;
pub use find::step as find;
pub use keys::{alternate_scroll, encode_named};
pub use link::at as link_at;
pub use paste::{confirm as confirm_paste, encode as encode_paste};
pub use select::{Select, apply as select};

use crate::{Message, Settings};

/// How the terminal looks: font, theme and cursor blink phase, from config and zoom.
pub struct Look {
    pub font: Font,
    /// Font size in points, zoom included.
    pub font_size: f32,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
    pub theme: crate::theme::Theme,
    /// Blink phase: `false` hides a blinking cursor.
    pub cursor_on: bool,
}

/// The font for `family` when that family is bundled or installed, otherwise Menlo.
/// A missing name would fall through to a proportional face and the columns would drift.
pub fn font(family: &'static str) -> Font {
    if bundled(family) || system_has(family) {
        return Font::with_name(family);
    }
    tracing::warn!("font family {family:?} is not installed; using Menlo");
    Font::with_name("Menlo")
}

/// Family names in the bundled faces. Read from the bytes, not from iced's font system:
/// that scan is started later, on another thread, so it can overlap the GPU setup.
fn bundled(family: &str) -> bool {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let mut db = fontdb::Database::new();
            for bytes in crate::FONTS {
                db.load_font_source(fontdb::Source::Binary(Arc::new(bytes)));
            }
            let mut names = Vec::new();
            for face in db.faces() {
                for (name, _) in &face.families {
                    if !names.iter().any(|have: &String| have == name) {
                        names.push(name.clone());
                    }
                }
            }
            names
        })
        .iter()
        .any(|name| name == family)
}

fn system_has(family: &str) -> bool {
    font_system()
        .write()
        .expect("font system")
        .raw()
        .db()
        .faces()
        .any(|face| face.families.iter().any(|(name, _)| name == family))
}

impl Look {
    /// What the cell size depends on, including the window scale: the snapped row height
    /// changes with it.
    fn metrics(&self, scale: f32) -> (Font, f32, f32, f32) {
        (self.font, self.font_size, self.line_height, scale)
    }
}

/// A label at the right end of the cursor's row: the git branch, while at a prompt.
pub struct Pill {
    pub label: String,
    pub ink: iced::Color,
    pub fill: iced::Color,
}

pub struct View<'a> {
    /// Which shell this view draws. Resize and focus messages carry it.
    id: u64,
    /// Keyboard and the mouse go here. Other panes only report their size.
    active: bool,
    /// Draw a shade over a pane that does not have focus.
    dim: bool,
    snapshot: &'a Snapshot,
    /// The pane's current size; when the layout needs another, it sends [`Message::Resize`].
    size: PaneSize,
    /// Window scale factor: physical pixels per logical one. Drawing snaps to that grid.
    scale: f32,
    /// The window has keyboard focus.
    focused: bool,
    /// Keys reach the shell. Off while the command palette is open.
    keyboard: bool,
    /// Viewport rows whose command exited non-zero.
    failed: &'a [usize],
    pill: Option<Pill>,
    settings: Settings,
    look: &'a Look,
}

impl<'a> View<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        active: bool,
        dim: bool,
        snapshot: &'a Snapshot,
        size: PaneSize,
        scale: f32,
        focused: bool,
        keyboard: bool,
        failed: &'a [usize],
        pill: Option<Pill>,
        settings: Settings,
        look: &'a Look,
    ) -> Self {
        Self {
            id,
            active,
            dim,
            snapshot,
            size,
            scale,
            focused,
            keyboard,
            failed,
            pill,
            settings,
            look,
        }
    }
}

/// Widget state: one cell in logical pixels, measured from the font, and input state.
struct State {
    cell: Size,
    /// The font metrics and scale `cell` was measured for.
    measured: (Font, f32, f32, f32),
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
            cell: render::measure_cell(self.look, self.scale),
            measured: self.look.metrics(self.scale),
            input: input::State::default(),
        })
    }

    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        // Zoom changes the look between events. Measure here too, so `draw` reads the
        // new cell once this view is painted.
        sync_cell(tree.state.downcast_mut::<State>(), self.look, self.scale);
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
        sync_cell(state, self.look, self.scale);
        let size = grid_size(layout.bounds().size(), state.cell, self.scale);
        // A redraw event reaches the widget before the frame is painted, and iced applies
        // this resize in that same pass, so the paint uses the new grid.
        if size != self.size {
            shell.publish(Message::Resize(self.id, size));
        }
        match event {
            Event::Window(window::Event::Rescaled(scale)) => shell.publish(Message::Scale(*scale)),
            Event::Window(window::Event::Focused) => shell.publish(Message::Focused(true)),
            Event::Window(window::Event::Unfocused) => shell.publish(Message::Focused(false)),
            // Every pane sees every press; only the one under the pointer takes focus.
            Event::Mouse(mouse::Event::ButtonPressed(_)) if cursor.is_over(layout.bounds()) => {
                shell.publish(Message::Focus(self.id));
            }
            _ => {}
        }
        if !self.active {
            return;
        }
        // The palette owns the keyboard, and a key that a text box earlier in the tree took
        // (tab search, rename, find) is not typed too. The shell still gets the mouse.
        if (!self.keyboard || shell.is_event_captured()) && matches!(event, Event::Keyboard(_)) {
            return;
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
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        input::mouse_interaction(self.snapshot, layout, cursor, state.cell, &state.input)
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
            self.look,
            self.scale,
            self.dim,
            self.failed,
            self.pill.as_ref(),
        );
    }
}

/// Store a fresh cell size when the font or the scale changed.
fn sync_cell(state: &mut State, look: &Look, scale: f32) {
    let metrics = look.metrics(scale);
    if state.measured != metrics {
        state.cell = render::measure_cell(look, scale);
        state.measured = metrics;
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
    fn missing_fonts_fall_back_to_menlo() {
        // Bundled, so it resolves even where it is not installed.
        let jetbrains = font("JetBrains Mono");
        assert_eq!(jetbrains, Font::with_name("JetBrains Mono"));
        assert_eq!(font("Menlo"), Font::with_name("Menlo"));
        assert_eq!(font("No Such Mono"), Font::with_name("Menlo"));
        // The draw path matches the family name exactly.
        assert_eq!(font("menlo"), Font::with_name("Menlo"));

        // 14 pt at line height 1.2 is 16.8 high: 17 pixels at 1x and at 2x. The window
        // loads the bundled faces into iced's font system; the test does it here.
        for bytes in crate::FONTS {
            font_system()
                .write()
                .unwrap()
                .load_font(std::borrow::Cow::Borrowed(bytes));
        }
        let look = Look {
            font: jetbrains,
            font_size: 14.0,
            line_height: 1.2,
            theme: crate::theme::Theme::default(),
            cursor_on: true,
        };
        let cell = |scale| render::measure_cell(&look, scale);
        assert!((cell(1.0).width - 8.4).abs() < 1e-3, "{:?}", cell(1.0));
        assert_eq!((cell(1.0).height, cell(2.0).height), (17.0, 17.0));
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
