//! The app without its window: key presses, clicks and drags go through the real widgets.
//! The shell is `cat`, so what reaches it shows on its screen.

use std::sync::MutexGuard;

use iced::advanced::mouse::Cursor;
use iced::advanced::renderer::Headless;
use iced::advanced::{clipboard, widget::Operation, widget::operation::Outcome};
use iced::event::Status;
use iced::futures::executor::block_on;
use iced::keyboard::key::{Code, Physical};
use iced::keyboard::{Location, Modifiers};
use iced::{Pixels, Point, Renderer};
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_runtime::window::Action as Ask;

use super::*;

const CMD: Modifiers = Modifiers::LOGO;
/// The apps would share a channel, so there is one at a time.
static ONE: Mutex<()> = Mutex::new(());

struct Driver {
    app: App,
    inbox: UnboundedReceiver<Message>,
    cache: Cache,
    renderer: Renderer,
    pointer: Point,
    /// What the app had the window do.
    window: Vec<&'static str>,
    _one: MutexGuard<'static, ()>,
}

/// The middle of the row in place `index` of the tab list. No row has a branch pill here.
fn tab(index: usize) -> Point {
    Point::new(80.0, 86.0 + 32.0 * index as f32)
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.app.config_path.parent().unwrap());
    }
}

fn screen(app: &App) -> String {
    let pane = &app.slot().unwrap().pane;
    pane.with_terminal(|terminal| terminal.screen_text())
}

impl Driver {
    /// `None` on a machine with no GPU: there is nothing to lay out text with.
    fn new(motion: bool) -> Option<Self> {
        let one = ONE.lock().unwrap_or_else(|err| err.into_inner());
        let renderer = block_on(<Renderer as Headless>::new(UI_FONT, Pixels(16.0), None))?;
        let dir = std::env::temp_dir().join(format!("grammi-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.toml");
        let text = format!(
            "[window]\nmotion = {motion}\n[shell]\nprogram = \"/bin/cat\"\nintegration = false\n"
        );
        std::fs::write(&config, text).unwrap();
        let (mut app, _) = App::new(Args::default(), config);
        assert_eq!(app.error, None);
        // The command index reads the history of whoever runs the tests.
        app.imported = true;
        let mut driver = Self {
            app,
            inbox: INBOX.lock().unwrap().take().unwrap(),
            cache: Cache::new(),
            renderer,
            pointer: Point::ORIGIN,
            window: Vec::new(),
            _one: one,
        };
        driver.point(Point::new(600.0, 300.0));
        Some(driver)
    }

    fn event(&mut self, event: Event) {
        self.widgets(event);
        // The window draws after that, and widgets look at what is under the pointer now.
        let redraw = window::Event::RedrawRequested(Instant::now());
        self.widgets(Event::Window(redraw));
    }

    /// Hand `event` to the widgets and what those say to the app, as the window does.
    fn widgets(&mut self, event: Event) {
        let mut messages = Vec::new();
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(self.app.view(), WINDOW, cache, &mut self.renderer);
        let (_, statuses) = ui.update(
            std::slice::from_ref(&event),
            Cursor::Available(self.pointer),
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        // `keyboard::listen` gets what no widget kept.
        if let (Event::Keyboard(event), [Status::Ignored]) = (event, &statuses[..])
            && !self.app.asking()
        {
            messages.extend(edit_key(event));
        }
        for message in messages {
            self.message(message);
        }
    }

    fn message(&mut self, message: Message) {
        let task = self.app.update(message);
        let Some(mut actions) = iced_runtime::task::into_stream(task) else {
            return;
        };
        while let Some(action) = block_on(actions.next()) {
            match action {
                iced_runtime::Action::Output(message) => self.message(message),
                iced_runtime::Action::Widget(operation) => self.operate(operation),
                iced_runtime::Action::Window(action) => match action {
                    Ask::GetLatest(channel) => {
                        let _ = channel.send(Some(window::Id::unique()));
                    }
                    Ask::Drag(_) => self.window.push("drag"),
                    Ask::ToggleMaximize(_) => self.window.push("zoom"),
                    _ => {}
                },
                // There is no clipboard.
                _ => {}
            }
        }
    }

    fn operate(&mut self, mut operation: Box<dyn Operation>) {
        loop {
            let cache = std::mem::take(&mut self.cache);
            let mut ui = UserInterface::build(self.app.view(), WINDOW, cache, &mut self.renderer);
            ui.operate(&self.renderer, operation.as_mut());
            self.cache = ui.into_cache();
            match operation.finish() {
                Outcome::Chain(next) => operation = next,
                _ => return,
            }
        }
    }

    fn key(&mut self, key: Key, code: Code, mods: Modifiers, repeat: bool) {
        let text = match &key {
            Key::Character(text) => Some(text.clone()),
            Key::Named(Named::Enter) => Some("\r".into()),
            _ => None,
        };
        let press = keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers: mods,
            text,
            repeat,
        };
        let held = |mods| Event::Keyboard(keyboard::Event::ModifiersChanged(mods));
        self.event(held(mods));
        self.event(Event::Keyboard(press));
        self.event(held(Modifiers::empty()));
    }

    fn named(&mut self, key: Named, code: Code) {
        self.key(Key::Named(key), code, Modifiers::empty(), false);
    }

    fn chord(&mut self, mods: Modifiers, letter: &str) {
        // The physical key matters only for layouts that are not Latin.
        self.key(Key::Character(letter.into()), Code::KeyA, mods, false);
    }

    fn write(&mut self, text: &str) {
        for letter in text.chars() {
            self.chord(Modifiers::empty(), &letter.to_string());
        }
    }

    fn point(&mut self, position: Point) {
        self.pointer = position;
        self.event(Event::Mouse(mouse::Event::CursorMoved { position }));
    }

    fn press(&mut self, at: Point) {
        self.point(at);
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        self.event(Event::Mouse(press));
    }

    fn release(&mut self) {
        let release = mouse::Event::ButtonReleased(mouse::Button::Left);
        self.event(Event::Mouse(release));
    }

    fn click(&mut self, at: Point) {
        self.press(at);
        self.release();
    }

    /// Handle what the shells say until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(&self.app) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "waited for {what}"
            );
            while let Ok(message) = self.inbox.try_recv() {
                self.message(message);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The front shell has got `text`, and nothing before it: a stray Enter is a blank line.
    fn shell_gets(&mut self, text: &str) {
        self.until(text, |app| screen(app).trim_end() == text);
    }

    fn order(&self) -> Vec<u64> {
        self.app.desk.tabs.iter().map(|tab| tab.id).collect()
    }
}

#[test]
fn tabs_open_move_and_close_by_key_and_mouse() {
    let Some(mut ui) = Driver::new(false) else {
        return;
    };
    ui.chord(CMD, "t");
    ui.chord(CMD, "t");
    assert_eq!((ui.order(), ui.app.desk.current), (vec![1, 2, 3], 2));
    ui.click(tab(0));
    assert_eq!(ui.app.desk.current, 0);

    // Dragging starts after a few pixels, passes the rows whose middle it crosses, and goes on
    // beside the list.
    ui.press(tab(0));
    ui.point(tab(0) + iced::Vector::new(0.0, 3.0));
    assert!(!ui.app.sidebar.drag.as_ref().unwrap().moving());
    ui.point(tab(1) + iced::Vector::new(300.0, 0.0));
    assert_eq!(ui.order(), [2, 1, 3]);
    ui.point(tab(9));
    ui.release();
    assert_eq!((ui.order(), ui.app.desk.current), (vec![2, 3, 1], 2));
    assert!(ui.app.sidebar.drag.is_none());

    // The close button is there under the pointer, also when another row moves there.
    ui.point(tab(0));
    assert_eq!(ui.app.sidebar.hover, Some(2));
    let close = Point::new(176.0, tab(0).y);
    ui.click(close);
    assert_eq!((ui.order(), ui.app.sidebar.hover), (vec![3, 1], Some(3)));
    ui.click(close);
    assert_eq!(ui.order(), [1]);
    ui.chord(CMD | Modifiers::SHIFT, "t");
    assert_eq!(ui.order(), [1, 4]);

    // It comes back with its name and its folder.
    let path = PathBuf::from("/tmp");
    let folder = ShellEvent::Cwd { host: None, path };
    ui.message(Message::Pane(4, PaneEvent::Shell(folder)));
    ui.chord(CMD | Modifiers::SHIFT, "r");
    ui.write("logs");
    ui.chord(CMD | Modifiers::SHIFT, "w");
    assert_eq!(ui.order(), [1]);
    ui.chord(CMD | Modifiers::SHIFT, "t");
    assert_eq!(
        (ui.order(), ui.app.tab_label(1)),
        (vec![1, 5], "logs".into())
    );
    let cwd = ui.app.slot().unwrap().cwd.as_deref();
    assert_eq!(cwd, Some(Path::new("/tmp")));
}

#[test]
fn a_tab_behind_shows_what_happened_in_it_until_it_is_in_front() {
    let Some(mut ui) = Driver::new(false) else {
        return;
    };
    ui.chord(CMD, "t");
    let start = || PaneEvent::Shell(ShellEvent::OutputStart { command: None });
    let end = |code| {
        PaneEvent::Shell(ShellEvent::CommandFinished {
            exit_code: Some(code),
        })
    };
    for (event, mark) in [
        (start(), Mark::Running),
        (end(1), Mark::Failed),
        (PaneEvent::Bell, Mark::Bell),
        (start(), Mark::Running),
        (end(0), Mark::Done),
    ] {
        ui.message(Message::Pane(1, event));
        assert!(ui.app.tab_mark(0) == Some(mark));
    }
    // Seen, so it is gone, also after going back.
    ui.chord(CMD, "1");
    ui.chord(CMD, "2");
    assert!(ui.app.tab_mark(0).is_none());
}

#[test]
fn the_title_bar_moves_and_zooms_the_window() {
    let Some(mut ui) = Driver::new(false) else {
        return;
    };
    let strip = Point::new(500.0, 16.0);
    ui.click(strip);
    assert_eq!(ui.window, ["drag"]);
    // A double-click does not drag as well, and a third click starts over.
    ui.click(strip);
    assert_eq!(ui.window, ["drag", "zoom"]);
    ui.click(strip);
    assert_eq!(ui.window, ["drag", "zoom", "drag"]);
    // The button in it is only a button.
    ui.click(Point::new(182.0, 16.0));
    assert!(!ui.app.sidebar.open);
    ui.click(Point::new(90.0, 16.0));
    assert!(ui.app.sidebar.open);
    assert_eq!(ui.window.len(), 3);
}

#[test]
fn a_double_click_renames_and_esc_keeps_the_old_name() {
    let Some(mut ui) = Driver::new(false) else {
        return;
    };
    ui.click(tab(0));
    ui.click(tab(0));
    // The old name is selected, so this replaces it. The chord is not typed.
    ui.write("build");
    ui.chord(CMD, "u");
    ui.named(Named::Enter, Code::Enter);
    assert_eq!(ui.app.tab_label(0), "build");
    ui.chord(CMD | Modifiers::SHIFT, "r");
    ui.write("other");
    ui.named(Named::Escape, Code::Escape);
    assert_eq!(
        (ui.app.tab_label(0).as_str(), ui.app.renaming),
        ("build", None)
    );
    // The keyboard is the shell's again.
    ui.write("ok");
    ui.shell_gets("ok");

    // A search does not hide the box.
    ui.chord(CMD | Modifiers::SHIFT, "a");
    ui.write("no such tab");
    ui.chord(CMD | Modifiers::SHIFT, "r");
    ui.write("last");
    // Neither does a click elsewhere leave it open: that keeps the name.
    ui.click(Point::new(80.0, 400.0));
    assert_eq!(
        (ui.app.tab_label(0).as_str(), ui.app.renaming),
        ("last", None)
    );
}

#[test]
fn the_palette_keeps_its_keys_to_itself() {
    let Some(mut ui) = Driver::new(false) else {
        return;
    };
    ui.chord(CMD, "k");
    ui.write("split");
    // A note that comes up meanwhile does not take the keyboard.
    ui.message(Message::Config(Err("a mistake".into())));
    ui.write(" right");
    let palette = ui.app.palette.as_ref().unwrap();
    assert_eq!(palette.query, "split right");
    ui.until("a match", |app| {
        app.palette.as_ref().unwrap().shown.len() == 1
    });
    // Enter picks, and holding it down does not press Enter in the shell.
    ui.named(Named::Enter, Code::Enter);
    let enter = Key::Named(Named::Enter);
    ui.key(enter, Code::Enter, Modifiers::empty(), true);
    assert!(ui.app.palette.is_none());
    assert_eq!(ui.app.desk.tab().grid.len(), 2);
    ui.write("ok");
    ui.shell_gets("ok");

    // Nothing to pick: it stays.
    ui.chord(CMD, "k");
    ui.write("zzzz");
    ui.until("no match", |app| {
        app.palette.as_ref().unwrap().shown.is_empty()
    });
    ui.named(Named::Enter, Code::Enter);
    assert!(ui.app.palette.is_some());
    // The close chord closes the palette and not the pane behind it. So does a click beside it.
    ui.chord(CMD, "w");
    assert!(ui.app.palette.is_none());
    assert_eq!(ui.app.desk.tab().grid.len(), 2);
    ui.chord(CMD, "k");
    ui.click(Point::new(40.0, 500.0));
    assert!(ui.app.palette.is_none());

    // The list of shortcuts has the keyboard too, until Esc.
    ui.chord(CMD, "/");
    ui.write("x");
    assert!(ui.app.sheet);
    ui.named(Named::Escape, Code::Escape);
    assert!(!ui.app.sheet);
    ui.write("!");
    ui.shell_gets("ok!");
}

#[test]
fn find_and_tab_search_let_go_of_the_keyboard() {
    let Some(mut ui) = Driver::new(false) else {
        return;
    };
    ui.chord(CMD, "f");
    ui.write("nothing");
    let find = ui.app.find.as_ref().unwrap();
    assert_eq!((find.query.as_str(), find.note), ("nothing", "No matches"));
    ui.named(Named::Escape, Code::Escape);
    assert!(ui.app.find.is_none());
    // A new tab takes the keyboard, wherever it was, and shows in the list.
    ui.chord(CMD | Modifiers::SHIFT, "a");
    ui.write("no such tab");
    assert!(ui.app.shown_tabs().is_empty());
    ui.chord(CMD, "t");
    assert_eq!(ui.app.shown_tabs(), [0, 1]);
    ui.write("ok");
    ui.shell_gets("ok");
}

#[test]
fn a_paste_of_several_lines_waits_for_an_answer() {
    let Some(mut ui) = Driver::new(false) else {
        return;
    };
    let paste = || Message::Pasted(Some("one\ntwo".into()));
    ui.message(paste());
    ui.write("x");
    ui.named(Named::Escape, Code::Escape);
    ui.message(paste());
    ui.named(Named::Enter, Code::Enter);
    assert!(ui.app.pending_paste.is_none());
    // The terminal shows both lines as they come, and `cat` the first one again.
    ui.until("the paste", |app| screen(app).matches("one").count() == 2);
    let screen = screen(&ui.app);
    assert!(screen.contains("two") && !screen.contains('x'), "{screen}");
}

#[test]
fn everything_that_moves_comes_to_rest() {
    let Some(mut ui) = Driver::new(true) else {
        return;
    };
    let rest = |ui: &mut Driver, what: &str| {
        assert!(ui.app.moving(), "{what} moves");
        let start = Instant::now();
        while ui.app.moving() {
            assert!(start.elapsed() < Duration::from_secs(1), "{what} stops");
            std::thread::sleep(Duration::from_millis(10));
            ui.message(Message::Tick);
        }
    };
    ui.chord(CMD, "t");
    rest(&mut ui, "a new tab");
    ui.chord(CMD, "d");
    rest(&mut ui, "the shade of a pane");
    ui.chord(CMD, "k");
    rest(&mut ui, "the palette");
    ui.named(Named::ArrowDown, Code::ArrowDown);
    rest(&mut ui, "the highlight");
    ui.named(Named::Escape, Code::Escape);
    assert!(!ui.app.moving(), "a closed panel is gone at once");
    ui.chord(CMD, "b");
    rest(&mut ui, "the sidebar");

    // More lines than fit, so there is something to scroll.
    let slot = ui.app.slot_mut().unwrap();
    slot.pane
        .with_terminal(|terminal| terminal.feed(&b"line\r\n".repeat(200)));
    sync(slot);
    ui.message(Message::Glide(30.0));
    rest(&mut ui, "the scrollback");
    let slot = ui.app.slot().unwrap();
    assert_eq!((slot.snapshot.display_offset, slot.up), (30, 0.0));
    ui.write("k");
    assert_eq!(ui.app.slot().unwrap().snapshot.display_offset, 0);
}
