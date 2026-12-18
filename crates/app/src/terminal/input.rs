//! Keyboard input for the terminal widget: events in, [`Message`]s out.

use iced::advanced::Shell;
use iced::advanced::layout::Layout;
use iced::{Event, Size, keyboard, mouse};
use myterm_core::Snapshot;

use super::keys;
use crate::Message;

/// Input state kept between events.
#[derive(Default)]
pub struct State {}

/// Handle one event for the focused terminal. `cell` is one cell in logical pixels.
#[allow(clippy::too_many_arguments)]
pub fn update(
    _state: &mut State,
    snapshot: &Snapshot,
    event: &Event,
    _layout: Layout<'_>,
    _cursor: mouse::Cursor,
    _cell: Size,
    shell: &mut Shell<'_, Message>,
) {
    // shortcut: the only pane always has focus; track focus per pane with splits in M4.
    if let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modifiers,
        text,
        ..
    }) = event
        && let Some(bytes) = keys::encode(key, *modifiers, text.as_deref(), snapshot.mode)
    {
        shell.publish(Message::Input(bytes));
        shell.capture_event();
    }
}
