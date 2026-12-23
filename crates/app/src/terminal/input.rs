//! Input for the terminal widget: keyboard, mouse and wheel events in, [`Message`]s out.

use grammi_core::Snapshot;
use grammi_core::alacritty_terminal::term::TermMode;
use iced::advanced::Shell;
use iced::advanced::layout::Layout;
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key, Location, Modifiers};
use iced::{Event, Point, Size, Vector, mouse};

use super::{keys, link, mouse_report, select};
use crate::config::OptionAsMeta;
use crate::{Message, Settings};

/// Input state kept between events.
#[derive(Default)]
pub struct State {
    modifiers: Modifiers,
    /// Left and right Option keys held: iced's `Modifiers` doesn't tell them apart.
    option: (bool, bool),
    /// Button of the last reported press, until its release is reported.
    button: Option<u8>,
    /// Cell of the last report, so motion within one cell sends nothing.
    cell: Option<(usize, usize)>,
    /// Wheel movement not sent yet, in columns and lines: trackpad pixels add up.
    scroll: (f32, f32),
    /// The button is down and the drag is a selection.
    selecting: bool,
    /// The last click of a double- or triple-click run.
    click: Option<select::Click>,
}

impl State {
    /// Whether the Option key held counts as Meta.
    fn meta(&self, setting: OptionAsMeta) -> bool {
        match setting {
            OptionAsMeta::None => false,
            OptionAsMeta::Left => self.option.0,
            OptionAsMeta::Right => self.option.1,
            OptionAsMeta::Both => true,
        }
    }
}

/// Where the grid is on screen, in logical pixels.
#[derive(Clone, Copy)]
pub struct Grid {
    /// The top left corner of the first cell, inside the pane's padding.
    pub origin: Point,
    pub cell: Size,
    /// How much higher the rows are drawn while the view is between two lines.
    pub up: f32,
    /// Physical pixels per logical one: trackpad scrolling comes in physical ones.
    pub scale: f32,
}

impl Grid {
    /// The column and row at `position`. In the padding, the closest ones.
    fn at(self, position: Point, snapshot: &Snapshot) -> (usize, usize) {
        // The line below the view shows too while it is between two lines.
        let rows = snapshot.rows.len() + usize::from(self.up > 0.0);
        let position = position + Vector::new(0.0, self.up);
        mouse_report::cell_at(position, self.origin, self.cell, snapshot.cols, rows)
    }
}

/// Handle one event for the focused terminal, which fills `layout`.
#[allow(clippy::too_many_arguments)]
pub fn update(
    state: &mut State,
    snapshot: &Snapshot,
    settings: Settings,
    event: &Event,
    layout: Layout<'_>,
    cursor: mouse::Cursor,
    grid: Grid,
    shell: &mut Shell<'_, Message>,
) {
    let mode = snapshot.mode;
    let message = match event {
        Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
            state.modifiers = *modifiers;
            // An Option release can go missing while the window is in the background.
            if !modifiers.alt() {
                state.option = (false, false);
            }
            None
        }
        Event::Keyboard(
            keyboard::Event::KeyPressed { key, location, .. }
            | keyboard::Event::KeyReleased { key, location, .. },
        ) if *key == Key::Named(Named::Alt) => {
            let down = matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { .. }));
            match location {
                Location::Left => state.option.0 = down,
                Location::Right => state.option.1 = down,
                _ => {}
            }
            None
        }
        // Shift+PageUp/PageDown page through the scrollback; the alternate screen has none.
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(page @ (Named::PageUp | Named::PageDown)),
            modifiers,
            ..
        }) if *modifiers == Modifiers::SHIFT && !mode.contains(TermMode::ALT_SCREEN) => {
            let rows = snapshot.rows.len() as f32;
            let up = *page == Named::PageUp;
            Some(Message::Glide(if up { rows } else { -rows }))
        }
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            location,
            modifiers,
            text,
            ..
        }) => {
            let meta = modifiers.alt() && state.meta(settings.option_as_meta);
            keys::encode(key, *location, *modifiers, text.as_deref(), meta, mode)
                .map(Message::Input)
        }
        Event::Mouse(event) => mouse(state, snapshot, *event, layout, cursor, grid),
        _ => None,
    };
    if let Some(message) = message {
        shell.publish(message);
        shell.capture_event();
    }
}

/// Mouse buttons and motion go to programs that ask for them; the wheel scrolls.
fn mouse(
    state: &mut State,
    snapshot: &Snapshot,
    event: mouse::Event,
    layout: Layout<'_>,
    cursor: mouse::Cursor,
    grid: Grid,
) -> Option<Message> {
    let (mode, mods) = (snapshot.mode, state.modifiers);
    let at = |position| grid.at(position, snapshot);
    let report = |button, pressed, at| mouse_report::encode(button, mods, at, pressed, mode);
    let over = cursor.position_over(layout.bounds());
    // Shift skips reporting: it is kept for selection (M3).
    let reporting = mode.intersects(TermMode::MOUSE_MODE) && !mods.shift();
    let bytes = match event {
        // Cmd+click opens a link and does not select or report the click.
        mouse::Event::ButtonPressed(mouse::Button::Left)
            if state.modifiers.command() && over.is_some() =>
        {
            return Some(Message::Link(at(over.unwrap())));
        }
        mouse::Event::ButtonPressed(mouse::Button::Left) if !reporting && over.is_some() => {
            let cell = at(over.unwrap());
            let (clicks, last) = select::clicks(state.click, cell);
            state.click = Some(last);
            state.selecting = true;
            let block = state.modifiers.alt();
            return Some(Message::Select(select::Select::Begin {
                cell,
                clicks,
                block,
            }));
        }
        mouse::Event::CursorMoved { position } if state.selecting => {
            return Some(Message::Select(select::Select::To(at(position))));
        }
        mouse::Event::ButtonReleased(mouse::Button::Left) if state.selecting => {
            state.selecting = false;
            return Some(Message::Select(select::Select::End));
        }
        mouse::Event::ButtonPressed(button) if reporting => {
            let (code, cell) = (button_code(button)?, at(over?));
            (state.button, state.cell) = (Some(code), Some(cell));
            report(code, true, cell)
        }
        mouse::Event::ButtonReleased(button)
            if state.button.is_some() && state.button == button_code(button) =>
        {
            let code = state.button.take()?;
            let cell = cursor.position().map(at).or(state.cell)?;
            report(code, false, cell).filter(|_| mode.intersects(TermMode::MOUSE_MODE))
        }
        mouse::Event::CursorMoved { position } if reporting => {
            // 1002 reports motion while a button is down; 1003 also without one, over the grid.
            let wanted = match state.button {
                Some(_) => mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
                None => mode.contains(TermMode::MOUSE_MOTION) && over.is_some(),
            };
            let cell = at(position);
            if !wanted || state.cell == Some(cell) {
                return None;
            }
            state.cell = Some(cell);
            report(state.button.unwrap_or(3) + 32, true, cell)
        }
        mouse::Event::WheelScrolled { delta } if over.is_some() => {
            let cell = grid.cell * grid.scale;
            let (x, y, trackpad) = match delta {
                mouse::ScrollDelta::Lines { x, y } => (x, y, false),
                mouse::ScrollDelta::Pixels { x, y } => (x / cell.width, y / cell.height, true),
            };
            // Keep the main axis only, so a vertical swipe sends no stray sideways scrolls.
            let (x, y) = if x.abs() > y.abs() {
                (x, 0.0)
            } else {
                (0.0, y)
            };
            // The view follows the fingers, part lines too. Programs only know whole lines.
            if trackpad && !mode.intersects(TermMode::MOUSE_MODE | TermMode::ALT_SCREEN) {
                return (y != 0.0).then_some(Message::Scroll(y));
            }
            let columns = whole_lines(&mut state.scroll.0, x);
            let lines = whole_lines(&mut state.scroll.1, y);
            if !mode.intersects(TermMode::MOUSE_MODE) {
                return (lines != 0).then_some(Message::Glide(lines as f32));
            }
            // One wheel button press per line: 64 up, 65 down, 66 left, 67 right.
            let cell = at(over?);
            let mut bytes = Vec::new();
            for (count, button) in [
                (lines, if lines > 0 { 64 } else { 65 }),
                (columns, if columns > 0 { 66 } else { 67 }),
            ] {
                bytes.extend(report(button, true, cell)?.repeat(count.unsigned_abs() as usize));
            }
            Some(bytes).filter(|bytes| !bytes.is_empty())
        }
        _ => None,
    };
    bytes.map(Message::Input)
}

/// xterm's number for a mouse button.
fn button_code(button: mouse::Button) -> Option<u8> {
    match button {
        mouse::Button::Left => Some(0),
        mouse::Button::Middle => Some(1),
        mouse::Button::Right => Some(2),
        _ => None,
    }
}

/// Adds `delta` lines to `carry` and takes out the whole ones; the fraction stays for next time.
fn whole_lines(carry: &mut f32, delta: f32) -> i32 {
    *carry += delta;
    let lines = carry.trunc();
    *carry -= lines;
    lines as i32
}

/// The I-beam over the terminal, or the arrow while its program reports the mouse.
pub fn mouse_interaction(
    snapshot: &Snapshot,
    layout: Layout<'_>,
    cursor: mouse::Cursor,
    grid: Grid,
    state: &State,
) -> mouse::Interaction {
    let Some(position) = cursor.position_over(layout.bounds()) else {
        return mouse::Interaction::None;
    };
    if state.modifiers.command() {
        let at = grid.at(position, snapshot);
        let row = snapshot.rows.get(at.1).map(Vec::as_slice).unwrap_or(&[]);
        if link::at(row, at.0).is_some() {
            return mouse::Interaction::Pointer;
        }
    }
    if snapshot.mode.intersects(TermMode::MOUSE_MODE) && !state.modifiers.shift() {
        mouse::Interaction::Idle
    } else {
        mouse::Interaction::Text
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::layout::Node;
    use iced::keyboard::key::{NativeCode, Physical};

    use super::*;

    const CELL: Size = Size::new(10.0, 20.0);
    const ORIGIN: Point = Point::new(12.0, 40.0);
    const GRID: Grid = Grid {
        origin: ORIGIN,
        cell: CELL,
        up: 0.0,
        scale: 1.0,
    };
    const SIZE: Size = Size::new(800.0, 480.0);

    /// A terminal widget's input side: 80 × 24 cells of `CELL` at `ORIGIN`.
    struct Term {
        state: State,
        snapshot: Snapshot,
        settings: Settings,
        cursor: mouse::Cursor,
        grid: Grid,
    }

    impl Term {
        fn new(mode: TermMode) -> Self {
            Term {
                state: State::default(),
                snapshot: Snapshot {
                    rows: vec![Vec::new(); 24],
                    cols: 80,
                    mode,
                    ..Snapshot::default()
                },
                settings: Settings::default(),
                cursor: mouse::Cursor::Available(ORIGIN),
                grid: GRID,
            }
        }

        /// What `event` publishes: input as text, scrolls as `scroll <lines>`, or as
        /// `glide <lines>` when they ease.
        fn send(&mut self, event: Event) -> Vec<String> {
            if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
                self.cursor = mouse::Cursor::Available(position);
            }
            let node = Node::new(SIZE).move_to(ORIGIN);
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            update(
                &mut self.state,
                &self.snapshot,
                self.settings,
                &event,
                Layout::new(&node),
                self.cursor,
                self.grid,
                &mut shell,
            );
            let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
            (messages.into_iter())
                .map(|message| match message {
                    Message::Input(bytes) => text(bytes),
                    Message::Scroll(lines) => format!("scroll {lines}"),
                    Message::Glide(lines) => format!("glide {lines}"),
                    Message::Select(select::Select::Begin { cell, .. }) => {
                        format!("select {cell:?}")
                    }
                    Message::Select(_) => "select".into(),
                    _ => "other".into(),
                })
                .collect()
        }
    }

    const NOTHING: [String; 0] = [];

    fn modifiers(modifiers: Modifiers) -> Event {
        Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers))
    }

    fn press(key: Key, modifiers: Modifiers, text: Option<&str>) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        })
    }

    /// An Option key going down or up, as macOS reports it: the key, then the modifiers.
    fn option(t: &mut Term, location: Location, down: bool, modifiers: Modifiers) {
        let (key, physical_key) = (
            Key::Named(Named::Alt),
            Physical::Unidentified(NativeCode::Unidentified),
        );
        let modified_key = key.clone();
        t.send(Event::Keyboard(match down {
            true => keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                location,
                modifiers,
                text: None,
                repeat: false,
            },
            false => keyboard::Event::KeyReleased {
                key,
                modified_key,
                physical_key,
                location,
                modifiers,
            },
        }));
        t.send(self::modifiers(modifiers));
    }

    fn option_b(t: &mut Term) -> Vec<String> {
        t.send(press(Key::Character("b".into()), Modifiers::ALT, Some("∫")))
    }

    #[test]
    fn option_as_meta_follows_the_option_key_held() {
        for (setting, left, right) in [
            (OptionAsMeta::None, "∫", "∫"),
            (OptionAsMeta::Left, "\x1bb", "∫"),
            (OptionAsMeta::Right, "∫", "\x1bb"),
            (OptionAsMeta::Both, "\x1bb", "\x1bb"),
        ] {
            let mut t = Term::new(TermMode::empty());
            t.settings.option_as_meta = setting;
            option(&mut t, Location::Left, true, Modifiers::ALT);
            assert_eq!(option_b(&mut t), [left], "{setting:?}, left Option");
            option(&mut t, Location::Left, false, Modifiers::empty());
            option(&mut t, Location::Right, true, Modifiers::ALT);
            assert_eq!(option_b(&mut t), [right], "{setting:?}, right Option");
        }
        // Left Option let go while the window was in the background, then right Option.
        let mut t = Term::new(TermMode::empty());
        option(&mut t, Location::Left, true, Modifiers::ALT);
        t.send(modifiers(Modifiers::empty()));
        option(&mut t, Location::Right, true, Modifiers::ALT);
        assert_eq!(option_b(&mut t), ["∫"]);
    }

    #[test]
    fn shift_page_keys_page_through_the_scrollback() {
        let page = |key| press(Key::Named(key), Modifiers::SHIFT, None);
        let mut t = Term::new(TermMode::empty());
        assert_eq!(t.send(page(Named::PageUp)), ["glide 24"]);
        assert_eq!(t.send(page(Named::PageDown)), ["glide -24"]);
        // The alternate screen has no scrollback: the program gets the key.
        let mut t = Term::new(TermMode::ALT_SCREEN);
        assert_eq!(t.send(page(Named::PageUp)), ["\x1b[5;2~"]);
    }

    fn wheel(delta: mouse::ScrollDelta) -> Event {
        Event::Mouse(mouse::Event::WheelScrolled { delta })
    }

    fn pixels(x: f32, y: f32) -> Event {
        wheel(mouse::ScrollDelta::Pixels { x, y })
    }

    fn lines(x: f32, y: f32) -> Event {
        wheel(mouse::ScrollDelta::Lines { x, y })
    }

    #[test]
    fn a_trackpad_moves_the_view_by_parts_of_a_line() {
        let mut t = Term::new(TermMode::empty());
        assert_eq!(t.send(pixels(0.0, 30.0)), ["scroll 1.5"]);
        assert_eq!(t.send(pixels(0.0, -5.0)), ["scroll -0.25"]);
        assert_eq!(t.send(pixels(40.0, 5.0)), NOTHING); // sideways
        // Twice the pixels for the same finger movement at 2x.
        t.grid.scale = 2.0;
        assert_eq!(t.send(pixels(0.0, 30.0)), ["scroll 0.75"]);
        // A wheel moves whole lines.
        assert_eq!(t.send(lines(0.0, 0.5)), NOTHING);
        assert_eq!(t.send(lines(0.0, -3.5)), ["glide -3"]);
        // Not over the terminal: nothing.
        t.cursor = mouse::Cursor::Available(Point::ORIGIN);
        assert_eq!(t.send(lines(0.0, 5.0)), NOTHING);
    }

    #[test]
    fn trackpad_pixels_add_up_to_lines_for_programs() {
        let mut t = Term::new(TermMode::ALT_SCREEN);
        assert_eq!(t.send(pixels(0.0, 30.0)), ["glide 1"]); // 1.5 lines, half carried
        assert_eq!(t.send(pixels(0.0, 10.0)), ["glide 1"]); // 0.5 + 0.5
        assert_eq!(t.send(pixels(0.0, -15.0)), NOTHING); // -0.75
        assert_eq!(t.send(pixels(0.0, -30.0)), ["glide -2"]); // -0.75 - 1.5
        assert_eq!(t.send(lines(0.0, -3.0)), ["glide -3"]); // -0.25 - 3
    }

    #[test]
    fn a_click_finds_its_cell_between_two_lines() {
        let press = |t: &mut Term| {
            t.send(moved(3.0, 2.0)); // 5 points into row 2
            t.send(button(true, mouse::Button::Left))
        };
        let mut t = Term::new(TermMode::empty());
        assert_eq!(press(&mut t), ["select (3, 2)"]);
        // The rows are drawn 16 points higher, so row 3 is under the pointer.
        t.grid.up = 16.0;
        t.send(button(false, mouse::Button::Left));
        assert_eq!(press(&mut t), ["select (3, 3)"]);
        // The line below the view shows at the bottom.
        t.send(button(false, mouse::Button::Left));
        t.send(moved(0.0, 23.0));
        let last = t.send(button(true, mouse::Button::Left));
        assert_eq!(last, ["select (0, 24)"]);
    }

    fn moved(col: f32, row: f32) -> Event {
        let (x, y) = (col * CELL.width + 5.0, row * CELL.height + 5.0);
        Event::Mouse(mouse::Event::CursorMoved {
            position: ORIGIN + iced::Vector::new(x, y),
        })
    }

    fn button(pressed: bool, button: mouse::Button) -> Event {
        Event::Mouse(match pressed {
            true => mouse::Event::ButtonPressed(button),
            false => mouse::Event::ButtonReleased(button),
        })
    }

    #[test]
    fn wheel_sends_wheel_buttons_in_mouse_mode() {
        let mut t = Term::new(TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE);
        assert_eq!(t.send(moved(3.0, 2.0)), NOTHING); // 1000 reports no motion
        assert_eq!(t.send(lines(0.0, 2.0)), ["\x1b[<64;4;3M\x1b[<64;4;3M"]);
        assert_eq!(t.send(lines(0.0, -1.0)), ["\x1b[<65;4;3M"]);
        assert_eq!(t.send(lines(-1.0, 0.2)), ["\x1b[<67;4;3M"]);
        t.send(modifiers(Modifiers::SHIFT));
        assert_eq!(t.send(pixels(0.0, 20.0)), ["\x1b[<68;4;3M"]);
    }

    #[test]
    fn clicks_and_drags_are_reported_when_asked() {
        use mouse::Button::{Left, Right};
        let mut t = Term::new(TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE);
        assert_eq!(t.send(moved(1.0, 1.0)), NOTHING); // 1002: no button, no report
        assert_eq!(t.send(button(true, Left)), ["\x1b[<0;2;2M"]);
        assert_eq!(t.send(moved(1.4, 1.0)), NOTHING); // same cell
        assert_eq!(t.send(moved(2.0, 1.0)), ["\x1b[<32;3;2M"]);
        assert_eq!(t.send(moved(200.0, -3.0)), ["\x1b[<32;80;1M"]); // clamped
        assert_eq!(t.send(button(false, Right)), NOTHING); // not the button pressed
        assert_eq!(t.send(button(false, Left)), ["\x1b[<0;80;1m"]);

        // 1003 in X10: motion without a button is button 3 plus 32, with Ctrl 16 more.
        let mut t = Term::new(TermMode::MOUSE_MOTION);
        t.send(modifiers(Modifiers::CTRL));
        assert_eq!(t.send(moved(0.0, 0.0)), ["\x1b[M\x53\x21\x21"]);
        assert_eq!(t.send(button(true, Right)), ["\x1b[M\x32\x21\x21"]);
        assert_eq!(t.send(button(false, Right)), ["\x1b[M\x33\x21\x21"]);
    }

    #[test]
    fn shift_and_plain_mode_skip_reporting() {
        let mut t = Term::new(TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE);
        t.send(modifiers(Modifiers::SHIFT));
        // Shift keeps the click for selection instead of reporting it.
        assert_eq!(t.send(button(true, mouse::Button::Left)), ["select (0, 0)"]);
        assert_eq!(t.send(button(false, mouse::Button::Left)), ["select"]);
        let mut t = Term::new(TermMode::empty());
        assert_eq!(t.send(button(true, mouse::Button::Left)), ["select (0, 0)"]);
    }

    #[test]
    fn pointer_is_an_ibeam_unless_the_program_reports_the_mouse() {
        let node = Node::new(SIZE).move_to(ORIGIN);
        let over = mouse::Cursor::Available(ORIGIN);
        let pointer = |mode, cursor| {
            let snapshot = Snapshot {
                mode,
                ..Snapshot::default()
            };
            mouse_interaction(
                &snapshot,
                Layout::new(&node),
                cursor,
                GRID,
                &State::default(),
            )
        };
        assert_eq!(pointer(TermMode::empty(), over), mouse::Interaction::Text);
        assert_eq!(
            pointer(TermMode::MOUSE_DRAG, over),
            mouse::Interaction::Idle
        );
        let away = mouse::Cursor::Unavailable;
        assert_eq!(pointer(TermMode::empty(), away), mouse::Interaction::None);
    }
}
