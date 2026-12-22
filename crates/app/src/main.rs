//! `grammi`: the iced app (window, tabs, splits, rendering, input, config).
//!
//! Debug flags: `--bench-startup` exits once the first frame with shell output
//! is drawn; `--screenshot <path> [--script <file>]` types the script, waits for
//! the output to settle, saves a PNG of the window and exits; `--focused` draws as
//! if the window had keyboard focus, without taking it; `--bench-latency` reports
//! keypress-to-frame latency (see `bench`). Those runs keep the window hidden.

mod bench;
mod config;
mod layout;
mod palette;
mod prompts;
mod script;
mod terminal;
mod theme;

use std::collections::HashMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use grammi_core::alacritty_terminal::grid::{Dimensions, Scroll};
use grammi_core::alacritty_terminal::term::TermMode;
use grammi_core::alacritty_terminal::vte::ansi::{
    Color as AnsiColor, CursorShape, CursorStyle, NamedColor,
};
use grammi_core::{EventSink, Pane, PaneConfig, PaneEvent, PaneSize, ShellEvent, Snapshot};
use grammi_features::{CommandIndex, Finder, GitStatus, Item, ItemKind};
use iced::clipboard;
use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use iced::futures::{Stream, StreamExt, stream};
use iced::keyboard::key::Named;
use iced::theme::Mode;
use iced::widget::pane_grid::{self, Axis, Direction};
use iced::widget::text::Wrapping;
use iced::widget::{
    Id, Stack, button, column, container, mouse_area, row, scrollable, text, text_input,
};
use iced::{Element, Fill, Padding, Size, Subscription, Task, keyboard, window};
use tracing_subscriber::EnvFilter;

use config::Config;
use terminal::Look;
use theme::Theme;

/// Half a blink period.
const BLINK: Duration = Duration::from_millis(530);
/// Width of the tab list on the left, in logical pixels.
const SIDEBAR: f32 = 200.0;
/// Height of the merged title bar, which the tab bar used to fill. The terminal and the tab
/// list start below it: AppKit may take a press there to move or zoom the window.
const TITLE_BAR: f32 = 32.0;
/// The bundled JetBrains Mono (OFL, `assets/fonts`), the default font.
const FONTS: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

fn main() -> iced::Result {
    let filter = EnvFilter::try_from_env("GRAMMI_LOG").unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    let args = parse_args(std::env::args().skip(1)).unwrap_or_else(|err| {
        eprintln!("grammi: {err}");
        std::process::exit(2);
    });
    // Benches and scripts must not open a window over whatever else is on screen.
    let show_window = !args.unattended();

    let app = iced::application(move || App::new(args.clone()), App::update, App::view);
    FONTS
        .into_iter()
        .fold(app, |app, font| app.font(font))
        .title(App::title)
        .subscription(App::subscription)
        .style(App::style)
        .window(window::Settings {
            size: Size::new(900.0, 600.0),
            visible: show_window,
            platform_specific: window::settings::PlatformSpecific {
                title_hidden: true,
                titlebar_transparent: true,
                fullsize_content_view: true,
            },
            ..window::Settings::default()
        })
        .run()
}

#[derive(Clone, Default)]
struct Args {
    bench_startup: bool,
    bench_latency: bool,
    screenshot: Option<PathBuf>,
    script: Vec<script::Step>,
    /// Draw as if focused: scripted windows open in the background.
    focused: bool,
}

impl Args {
    /// A bench or a script: nothing to show, and the window would cover other work.
    fn unattended(&self) -> bool {
        self.bench_startup
            || self.bench_latency
            || self.screenshot.is_some()
            || !self.script.is_empty()
    }
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bench-startup" => parsed.bench_startup = true,
            "--bench-latency" => parsed.bench_latency = true,
            "--focused" => parsed.focused = true,
            "--screenshot" => {
                parsed.screenshot = Some(args.next().ok_or("--screenshot needs a path")?.into())
            }
            "--script" => {
                let path = args.next().ok_or("--script needs a file")?;
                let src = std::fs::read_to_string(&path).map_err(|err| format!("{path}: {err}"))?;
                parsed.script = script::parse(&src);
            }
            other => tracing::warn!("ignoring unknown argument {other:?}"),
        }
    }
    Ok(parsed)
}

/// Settings the terminal's input follows, from config.toml.
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    /// `terminal.option_as_meta`.
    option_as_meta: config::OptionAsMeta,
    copy_on_select: bool,
    confirm_multiline_paste: bool,
}

/// App commands bound to keys (BRIEF §6); the script and, from M5, the palette run them by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    OpenConfig,
    Copy,
    Paste,
    Find,
    NewTab,
    Close,
    /// Tab 1–9.
    Tab(u8),
    TabPrev,
    TabNext,
    SplitRight,
    SplitDown,
    Focus(Direction),
    /// Zoom the focused pane, or restore it.
    ZoomPane,
    Rename,
    /// Put the keyboard in the search box over the tab list.
    SearchTabs,
    /// Open or close the command palette.
    Palette,
    PromptPrev,
    PromptNext,
    /// Copy the last command's output.
    CopyOutput,
}

impl Action {
    pub fn from_name(name: &str) -> Option<Action> {
        Some(match name {
            "zoom_in" => Action::ZoomIn,
            "zoom_out" => Action::ZoomOut,
            "zoom_reset" => Action::ZoomReset,
            "open_config" => Action::OpenConfig,
            "copy" => Action::Copy,
            "paste" => Action::Paste,
            "find" => Action::Find,
            "new_tab" => Action::NewTab,
            "close" => Action::Close,
            "split_right" => Action::SplitRight,
            "split_down" => Action::SplitDown,
            "zoom_pane" => Action::ZoomPane,
            "rename" => Action::Rename,
            "search_tabs" => Action::SearchTabs,
            "palette" => Action::Palette,
            "prompt_prev" => Action::PromptPrev,
            "prompt_next" => Action::PromptNext,
            "copy_output" => Action::CopyOutput,
            _ => return None,
        })
    }
}

struct App {
    args: Args,
    config: Config,
    config_path: PathBuf,
    settings: Settings,
    look: Look,
    /// The system appearance, for `theme = "auto"`.
    mode: Mode,
    /// A config or theme error, shown in a bar until the next good save.
    error: Option<String>,
    slots: HashMap<u64, Slot>,
    desk: layout::Desk,
    next_id: u64,
    /// Tab under the pointer, so its close button shows.
    hover: Option<usize>,
    /// Tab being dragged to reorder.
    dragging: Option<usize>,
    /// A shell in the tab whose name box is open. The tab is found by it, so the box stays
    /// with its tab when tabs move or close.
    renaming: Option<u64>,
    rename_text: String,
    /// The tab search box. The sidebar lists only the tabs that match it.
    tab_query: String,
    scale: f32,
    /// The window has keyboard focus.
    focused: bool,
    /// For the benchmarks: the shell's first output reached the snapshot.
    has_output: bool,
    /// `--bench-latency` state.
    latency: Option<bench::Latency>,
    /// Cmd+F. `None` hides the bar.
    find: Option<Find>,
    /// A multi-line paste waiting for confirmation.
    pending_paste: Option<String>,
    /// Opened after the first frame, so startup does not wait on SQLite.
    index: Option<CommandIndex>,
    /// Shell events that arrived before the index was opened.
    index_pending: Vec<(u64, ShellEvent)>,
    imported: bool,
    palette: Option<palette::Palette>,
    finder: Option<Finder>,
    /// Prompt last jumped to, so the next jump continues from there.
    prompt_at: Option<usize>,
}

/// The find bar.
struct Find {
    query: String,
    regex: bool,
    /// The pattern did not compile.
    bad: bool,
}

/// One shell and what the view draws for it.
struct Slot {
    pane: Pane,
    snapshot: Snapshot,
    size: PaneSize,
    /// OSC 0/2.
    title: String,
    cwd: Option<PathBuf>,
    /// OSC 7 host, when it is not this machine.
    host: Option<String>,
    /// Viewport rows of commands that exited non-zero.
    failed: Vec<usize>,
    /// The repository `cwd` is in, as of the last prompt.
    git: Option<GitStatus>,
    /// Counts the questions put to git, so a late answer to an old one is dropped.
    git_asked: u64,
    /// The shell is waiting at a prompt (OSC 133 B, until C).
    prompting: bool,
}

#[derive(Clone)]
enum Message {
    Pane(u64, PaneEvent),
    /// Git's answer for this shell's folder, with the number of the question.
    Git(u64, u64, Option<GitStatus>),
    /// Bytes for the program; the view first scrolls back to the bottom.
    Input(Vec<u8>),
    /// A named key from `--script`.
    Key(Named),
    /// The wheel outside mouse reporting, in lines up (negative: down): arrow keys on the
    /// alternate screen, else the view moves through the scrollback.
    Scroll(i32),
    Resize(u64, PaneSize),
    /// A divider moved.
    SplitResize(pane_grid::ResizeEvent),
    /// The pointer went down in this shell.
    Focus(u64),
    TabHover(Option<usize>),
    /// The pointer left this tab's row. Rows report it in any order around the next
    /// row's [`Message::TabHover`], so it clears only its own row.
    TabLeave(usize),
    TabDrag(usize),
    TabEnter(usize),
    TabDrop,
    CloseTab(usize),
    RenameText(String),
    RenameSubmit,
    TabQuery(String),
    /// Enter in the tab search: go to the first match.
    TabGo,
    /// Esc, also when a text box took it: drops a rename, else clears the tab search.
    Escape,
    Scale(f32),
    /// The window gained (`true`) or lost keyboard focus.
    Focused(bool),
    Action(Action),
    /// Half a cursor blink period passed.
    Blink,
    /// The config file was saved.
    Config(Result<Config, String>),
    /// A theme file was saved.
    Theme,
    /// The mouse is selecting.
    Select(terminal::Select),
    /// Cmd+click at a viewport cell.
    Link((usize, usize)),
    /// Clipboard contents for Cmd+V.
    Pasted(Option<String>),
    /// The multi-line paste bar: paste, or drop it.
    PasteAnswer(bool),
    FindQuery(String),
    /// Next (`true`) or previous match.
    FindStep(bool),
    FindRegex,
    PaletteQuery(String),
    /// Move the palette selection by this many rows.
    PaletteMove(i32),
    PaletteGo,
    /// Enter with Shift: open the host in a split instead of a tab.
    PaletteSplit,
    /// Choose the row at this index in the visible list.
    PalettePick(usize),
    PaletteClose,
    /// The fuzzy matcher has new results.
    FinderReady,
    /// Open the command index now that the first frame has been drawn.
    IndexReady,
    SystemTheme(Mode),
    /// `--script` typed everything and the output settled.
    ScriptDone,
    /// A frame started at this time (benchmarks only).
    Frame(std::time::Instant),
    /// Time to type the next `--bench-latency` key.
    Probe,
}

impl App {
    fn new(args: Args) -> (Self, Task<Message>) {
        let config_path = config::path();
        let loaded = config::load(&config_path);
        let latency = args.bench_latency.then(bench::Latency::default);
        let mut app = App {
            latency,
            args,
            settings: Settings::default(),
            look: look(&Config::default(), 0.0),
            config: Config::default(),
            config_path,
            mode: Mode::None,
            error: None,
            slots: HashMap::new(),
            desk: layout::Desk::new(1),
            next_id: 2,
            hover: None,
            dragging: None,
            renaming: None,
            rename_text: String::new(),
            tab_query: String::new(),
            scale: 1.0,
            focused: true,
            has_output: false,
            find: None,
            pending_paste: None,
            index: None,
            index_pending: Vec::new(),
            imported: false,
            palette: None,
            finder: None,
            prompt_at: None,
        };
        match loaded {
            Ok(config) => app.apply(config),
            Err(err) => {
                tracing::warn!("{err}; using the default settings");
                app.apply(Config::default());
                app.error = Some(err);
            }
        }
        // Scan the system fonts and start the shell now, before the window and GPU are up,
        // so their startup overlaps.
        std::thread::spawn(iced::advanced::graphics::text::font_system);
        let (tx, rx) = mpsc::unbounded();
        *INBOX.lock().unwrap() = Some(rx);
        *INBOX_TX.lock().unwrap() = Some(tx.clone());
        let spawned = app.spawn(tx);
        let scale = window::latest()
            .and_then(window::scale_factor)
            .map(Message::Scale);
        let mode = iced::system::theme().map(Message::SystemTheme);
        (app, Task::batch([spawned, scale, mode]))
    }

    /// Use `config`: input settings, look and the pane's options. Zoom carries over.
    fn apply(&mut self, config: Config) {
        let zoom = self.look.font_size - self.config.font.size;
        self.settings = settings(&config);
        self.look = Look {
            cursor_on: self.look.cursor_on,
            ..look(&config, zoom)
        };
        self.config = config;
        self.error = None;
        self.select_theme();
        let (lines, cursor) = (
            self.config.terminal.scrollback_lines,
            cursor_style(&self.config.cursor),
        );
        for slot in self.slots.values_mut() {
            slot.pane
                .with_terminal(|terminal| terminal.set_options(lines, cursor));
            sync(slot);
        }
    }

    fn select_theme(&mut self) {
        let dir = self.config_path.with_file_name("themes");
        match theme::select(&self.config.theme.name, self.mode, &dir) {
            Ok(theme) => self.look.theme = theme,
            Err(err) => {
                tracing::warn!("{err}");
                self.look.theme = Theme::default();
                self.error = Some(err);
            }
        }
        self.share_palette();
    }

    /// Give the pane the theme's colors, so programs that ask (OSC 4/10/11) get them.
    fn share_palette(&self) {
        let colors = self.look.theme.colors();
        for slot in self.slots.values() {
            slot.pane
                .with_terminal(|terminal| terminal.set_palette(colors));
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Pane(id, PaneEvent::Wakeup) => {
                let Some(slot) = self.slots.get_mut(&id) else {
                    return Task::none();
                };
                sync(slot);
                let cursor = slot.snapshot.cursor.map(|cursor| cursor.col);
                let output = slot
                    .snapshot
                    .rows
                    .iter()
                    .flatten()
                    .any(|cell| cell.c != ' ');
                self.prompt_at = None;
                if let Some(latency) = &mut self.latency {
                    latency.output(cursor);
                }
                if !self.has_output {
                    self.has_output = output;
                }
                // SQLite waits until the prompt is on screen, so it is not part of startup.
                if self.has_output && !self.imported && !self.args.unattended() {
                    self.imported = true;
                    return Task::done(Message::IndexReady);
                }
            }
            Message::Pane(id, PaneEvent::Title(title)) => {
                if let Some(slot) = self.slots.get_mut(&id) {
                    slot.title = title.unwrap_or_else(|| "grammi".into());
                }
            }
            Message::Pane(id, PaneEvent::Shell(event)) => {
                if let Some(index) = &self.index {
                    index.ingest(id, &event);
                } else if !self.args.unattended() {
                    self.index_pending.push((id, event.clone()));
                }
                let Some(slot) = self.slots.get_mut(&id) else {
                    return Task::none();
                };
                match event {
                    ShellEvent::CommandStart => slot.prompting = true,
                    ShellEvent::OutputStart { .. } => slot.prompting = false,
                    _ => {}
                }
                if let ShellEvent::Cwd { host, path } = event {
                    let local = local_host();
                    slot.host = host.filter(|host| local.as_ref() != Some(host));
                    slot.cwd = Some(path);
                    // OSC 7 comes with every prompt, so this also follows `git switch`.
                    ask_git(id, slot);
                }
            }
            Message::Git(id, asked, git) => {
                if let Some(slot) = self.slots.get_mut(&id)
                    && slot.git_asked == asked
                {
                    slot.git = git;
                }
            }
            Message::Pane(id, PaneEvent::Exited(_)) => return self.close(id),
            Message::Pane(_, PaneEvent::ClipboardStore(text)) => return clipboard::write(text),
            Message::Pane(_, _) => {}
            Message::Focus(id) => {
                self.end_rename(true);
                self.focus_id(id);
            }
            Message::SplitResize(event) => {
                self.desk.tab_mut().grid.resize(event.split, event.ratio)
            }
            Message::TabHover(index) => self.hover = index,
            Message::TabLeave(index) => {
                if self.hover == Some(index) {
                    self.hover = None;
                }
            }
            // A press on a row selects its tab and may start a drag. It ends a rename, as a
            // click away from the box does in Finder.
            Message::TabDrag(index) => {
                self.end_rename(true);
                self.desk.select(index);
                self.dragging = Some(index);
            }
            Message::TabEnter(index) => {
                if let Some(from) = self.dragging {
                    self.desk.swap_tabs(from, index);
                    self.dragging = Some(index);
                }
            }
            Message::TabDrop => self.dragging = None,
            Message::CloseTab(index) => {
                let closed = self.desk.close_tab(index);
                return self.closed(closed);
            }
            Message::RenameText(text) => self.rename_text = text,
            Message::RenameSubmit => self.end_rename(true),
            Message::TabQuery(query) => self.tab_query = query,
            Message::TabGo => {
                if !self.tab_query.trim().is_empty()
                    && let Some(&index) = self.shown_tabs().first()
                {
                    self.desk.select(index);
                }
                self.tab_query.clear();
                // Back to the shell.
                return iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
            }
            Message::Escape if self.renaming.is_some() => self.end_rename(false),
            Message::Escape => self.tab_query.clear(),
            Message::Select(select) => return self.select(select),
            Message::Link(cell) => self.open_link(cell),
            Message::Pasted(text) => return self.pasted(text.unwrap_or_default()),
            Message::PasteAnswer(false) => self.pending_paste = None,
            Message::PasteAnswer(true) => {
                if let Some(text) = self.pending_paste.take() {
                    self.write_paste(text);
                }
            }
            Message::FindQuery(query) => {
                if let Some(find) = &mut self.find {
                    find.query = query;
                    find.bad = false;
                }
                self.search(true, true);
            }
            Message::FindStep(forward) => self.search(forward, false),
            Message::PaletteQuery(query) => {
                if let Some(palette) = &mut self.palette {
                    palette.query = query;
                    palette.selected = 0;
                }
                self.filter_palette();
            }
            Message::PaletteMove(delta) => {
                if let Some(palette) = &mut self.palette {
                    palette.selected =
                        palette::move_by(palette.selected, palette.shown.len(), delta);
                }
            }
            Message::PalettePick(index) => {
                if let Some(palette) = &mut self.palette {
                    palette.selected = index;
                }
                return self.confirm_palette(false);
            }
            Message::PaletteGo => return self.confirm_palette(false),
            Message::PaletteSplit => return self.confirm_palette(true),
            Message::PaletteClose => self.palette = None,
            Message::FinderReady => {
                // set_items notifies once per row; an empty query does not use those results.
                if self
                    .palette
                    .as_ref()
                    .is_some_and(|palette| !palette.query.is_empty())
                {
                    self.filter_palette();
                }
            }
            Message::IndexReady => self.open_index(),
            Message::FindRegex => {
                if let Some(find) = &mut self.find {
                    find.regex = !find.regex;
                    find.bad = false;
                }
                self.search(true, true);
            }
            Message::Input(bytes) => {
                self.look.cursor_on = true;
                self.write(bytes);
            }
            Message::Key(key) => {
                let mode = self
                    .slot()
                    .map(|slot| slot.snapshot.mode)
                    .unwrap_or_default();
                if let Some(bytes) = terminal::encode_named(key, mode) {
                    self.write(bytes);
                }
            }
            Message::Scroll(lines) => {
                let mode = self
                    .slot()
                    .map(|slot| slot.snapshot.mode)
                    .unwrap_or_default();
                match terminal::alternate_scroll(lines, mode) {
                    Some(arrows) => self.write(arrows),
                    None => self.scroll(Scroll::Delta(lines)),
                }
            }
            Message::Resize(id, size) => {
                if let Some(slot) = self.slots.get_mut(&id) {
                    slot.size = size;
                    slot.pane.resize(size);
                    sync(slot);
                }
            }
            Message::Scale(scale) => self.scale = scale,
            Message::Focused(_) if self.args.focused => {}
            Message::Focused(focused) => {
                self.focused = focused;
                self.look.cursor_on = true;
                let report = self
                    .slot()
                    .is_some_and(|slot| slot.snapshot.mode.contains(TermMode::FOCUS_IN_OUT));
                if report {
                    self.write(if focused {
                        b"\x1b[I".to_vec()
                    } else {
                        b"\x1b[O".to_vec()
                    });
                }
            }
            Message::Action(action) => return self.run(action),
            Message::Blink => self.look.cursor_on = !self.look.cursor_on,
            Message::Config(Ok(config)) => self.apply(config),
            Message::Config(Err(err)) => {
                tracing::warn!("{err}");
                self.error = Some(err);
            }
            Message::Theme => {
                // A bad config.toml stays on the bar. A theme error is replaced by this read.
                let config_error = self
                    .error
                    .clone()
                    .filter(|err| err.starts_with("config.toml"));
                self.error = None;
                self.select_theme();
                if self.error.is_none() {
                    self.error = config_error;
                }
            }
            Message::SystemTheme(mode) => {
                self.mode = mode;
                self.select_theme();
            }
            Message::ScriptDone => {
                if let Some(path) = self.args.screenshot.clone() {
                    return window::latest()
                        .and_then(window::screenshot)
                        .then(move |shot| {
                            if let Err(err) = write_png(&path, &shot) {
                                tracing::error!("cannot write {}: {err}", path.display());
                            }
                            iced::exit()
                        });
                }
            }
            // The first prompt is on screen: stop the clock without timing the teardown.
            Message::Frame(_) if self.args.bench_startup => std::process::exit(0),
            Message::Frame(at) => {
                if let Some(report) = self.latency.as_mut().and_then(|l| l.frame(at)) {
                    println!("{report}");
                    std::process::exit(0);
                }
            }
            Message::Probe => {
                let col = self
                    .slot()
                    .and_then(|slot| slot.snapshot.cursor.map(|cursor| cursor.col));
                if self
                    .latency
                    .as_mut()
                    .is_some_and(|latency| latency.probe(col))
                {
                    self.write(b"x".to_vec());
                }
            }
        }
        Task::none()
    }

    fn run(&mut self, action: Action) -> Task<Message> {
        let size = self.config.font.size;
        match action {
            Action::ZoomIn => {
                self.look.font_size = (self.look.font_size + 1.0).min(config::FONT_SIZES.1);
            }
            Action::ZoomOut => {
                self.look.font_size = (self.look.font_size - 1.0).max(config::FONT_SIZES.0);
            }
            Action::ZoomReset => {
                self.look.font_size = size.clamp(config::FONT_SIZES.0, config::FONT_SIZES.1);
            }
            Action::OpenConfig => {
                if let Err(err) = config::open(&self.config_path) {
                    tracing::error!("cannot open {}: {err}", self.config_path.display());
                }
            }
            Action::Copy => {
                let text = self.slot().and_then(|slot| {
                    slot.pane
                        .with_terminal(|terminal| terminal.term().selection_to_string())
                });
                if let Some(text) = text.filter(|text| !text.is_empty()) {
                    return clipboard::write(text);
                }
            }
            Action::Paste => return clipboard::read().map(Message::Pasted),
            Action::NewTab => return self.open_shell(None),
            Action::Close => return self.close(self.desk.focused_id()),
            Action::Tab(n) => self.desk.select(n.saturating_sub(1) as usize),
            Action::TabPrev => self.desk.cycle(-1),
            Action::TabNext => self.desk.cycle(1),
            Action::SplitRight => return self.open_shell(Some(Axis::Vertical)),
            Action::SplitDown => return self.open_shell(Some(Axis::Horizontal)),
            Action::Focus(direction) => self.desk.focus_neighbor(direction),
            Action::ZoomPane => self.desk.zoom(),
            Action::Rename => {
                self.end_rename(true);
                self.rename_text = self.tab_label(self.desk.current);
                self.renaming = Some(self.desk.focused_id());
                // Selected, so typing replaces the name.
                return iced::widget::operation::focus(Id::new("rename"))
                    .chain(iced::widget::operation::select_all(Id::new("rename")));
            }
            Action::SearchTabs => return iced::widget::operation::focus(Id::new("tab_search")),
            Action::Find => {
                self.find = match self.find.take() {
                    Some(_) => None,
                    None => Some(Find {
                        query: String::new(),
                        regex: false,
                        bad: false,
                    }),
                };
                if self.find.is_some() {
                    return iced::widget::operation::focus(Id::new("find"));
                }
            }
            Action::Palette => return self.toggle_palette(),
            Action::PromptPrev => self.jump(true),
            Action::PromptNext => self.jump(false),
            Action::CopyOutput => return self.copy_output(),
        }
        Task::none()
    }

    fn select(&mut self, select: terminal::Select) -> Task<Message> {
        let copy_on_select = self.settings.copy_on_select;
        let Some(slot) = self.slot_mut() else {
            return Task::none();
        };
        let copy = match select {
            terminal::Select::End if copy_on_select => slot
                .pane
                .with_terminal(|terminal| terminal.term().selection_to_string()),
            other => {
                let snapshot = slot.snapshot.clone();
                slot.pane.with_terminal(|terminal| {
                    terminal::select(terminal.term_mut(), &snapshot, other)
                });
                None
            }
        };
        let slot = self.slot_mut().expect("focused shell");
        sync(slot);
        match copy.filter(|text| !text.is_empty()) {
            Some(text) => clipboard::write(text),
            None => Task::none(),
        }
    }

    fn open_link(&self, (col, row): (usize, usize)) {
        let Some(url) = self.slot().and_then(|slot| {
            slot.snapshot
                .rows
                .get(row)
                .and_then(|cells| terminal::link_at(cells, col))
        }) else {
            return;
        };
        if let Err(err) = std::process::Command::new("/usr/bin/open")
            .arg(&url)
            .spawn()
        {
            tracing::error!("cannot open {url}: {err}");
        }
    }

    fn pasted(&mut self, text: String) -> Task<Message> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.is_empty() {
            return Task::none();
        }
        if terminal::confirm_paste(&text, self.settings.confirm_multiline_paste) {
            self.pending_paste = Some(text);
            return Task::none();
        }
        self.write_paste(text);
        Task::none()
    }

    fn write_paste(&mut self, text: String) {
        let bracketed = self
            .slot()
            .is_some_and(|slot| slot.snapshot.mode.contains(TermMode::BRACKETED_PASTE));
        self.write(terminal::encode_paste(&text, bracketed));
    }

    /// `from_top` restarts at the top of the scrollback. A query change does that;
    /// Next and Previous continue from the current match.
    fn search(&mut self, forward: bool, from_top: bool) {
        let Some(find) = &self.find else {
            return;
        };
        if find.query.is_empty() {
            return;
        }
        let (query, regex) = (find.query.clone(), find.regex);
        let Some(slot) = self.slot_mut() else {
            return;
        };
        match slot.pane.with_terminal(|terminal| {
            terminal::find(terminal.term_mut(), &query, regex, forward, from_top)
        }) {
            Ok(true) => {
                let slot = self.slot_mut().expect("focused shell");
                sync(slot);
            }
            Err(()) => {
                if let Some(find) = &mut self.find {
                    find.bad = true;
                }
            }
            Ok(false) => {}
        }
    }

    /// Send input to the program, scrolling back to the bottom first like other terminals do.
    fn write(&mut self, bytes: Vec<u8>) {
        let away = self
            .slot()
            .is_some_and(|slot| slot.snapshot.display_offset != 0);
        if away {
            self.scroll(Scroll::Bottom);
        }
        if let Some(slot) = self.slot() {
            slot.pane.write(bytes);
        }
    }

    /// Move the view through the scrollback.
    fn scroll(&mut self, scroll: Scroll) {
        if let Some(slot) = self.slot_mut() {
            slot.pane
                .with_terminal(|terminal| terminal.term_mut().scroll_display(scroll));
            sync(slot);
        }
    }

    fn toggle_palette(&mut self) -> Task<Message> {
        if self.palette.take().is_some() {
            return Task::none();
        }
        let mut items = Vec::new();
        if let Some(index) = &self.index {
            for record in index.recent(1000) {
                items.push(Item {
                    kind: ItemKind::History {
                        cwd: record.cwd,
                        failed: record.exit_code.is_some_and(|code| code != 0),
                    },
                    text: record.command,
                });
            }
        }
        for text in grammi_features::load_snippets(&self.config_path.with_file_name("snippets")) {
            items.push(Item {
                kind: ItemKind::Snippet,
                text,
            });
        }
        // Only where the last prompt was in a repository: no git process anywhere else.
        if let Some(slot) = self.slot().filter(|slot| slot.git.is_some())
            && let Some(dir) = &slot.cwd
        {
            for text in grammi_features::git_switches(dir) {
                items.push(Item {
                    kind: ItemKind::Branch,
                    text,
                });
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            for host in grammi_features::ssh_hosts(&PathBuf::from(home).join(".ssh/config")) {
                items.push(Item {
                    kind: ItemKind::Host,
                    text: host,
                });
            }
        }
        for (name, _) in palette::actions() {
            items.push(Item {
                kind: ItemKind::Action,
                text: (*name).to_owned(),
            });
        }
        let shown = (0..items.len().min(50)).collect();
        self.finder.get_or_insert_with(|| {
            Finder::new(Arc::new(|| {
                if let Some(tx) = INBOX_TX.lock().unwrap().clone() {
                    let _ = tx.unbounded_send(Message::FinderReady);
                }
            }))
        });
        if let Some(finder) = &mut self.finder {
            finder.set_items(items.clone());
        }
        self.palette = Some(palette::Palette {
            query: String::new(),
            selected: 0,
            items,
            shown,
        });
        iced::widget::operation::focus(Id::new("palette"))
    }

    fn filter_palette(&mut self) {
        let Some(query) = self.palette.as_ref().map(|palette| palette.query.clone()) else {
            return;
        };
        let shown = if query.is_empty() {
            let len = self
                .palette
                .as_ref()
                .map(|palette| palette.items.len())
                .unwrap_or(0);
            (0..len.min(50)).collect()
        } else if let Some(finder) = &mut self.finder {
            finder.set_pattern(&query);
            finder.matches(50).into_iter().map(|row| row.item).collect()
        } else {
            Vec::new()
        };
        if let Some(palette) = &mut self.palette {
            palette.selected = palette.selected.min(shown.len().saturating_sub(1));
            palette.shown = shown;
        }
    }

    fn confirm_palette(&mut self, split: bool) -> Task<Message> {
        let pick = self
            .palette
            .as_ref()
            .and_then(|palette| palette::choose(&palette.items, &palette.shown, palette.selected));
        self.palette = None;
        match pick {
            Some(palette::Pick::Insert(text)) => {
                self.write(text.into_bytes());
                Task::none()
            }
            Some(palette::Pick::Run(action)) => self.run(action),
            Some(palette::Pick::Ssh(host)) => self.open_ssh(host, split),
            None => Task::none(),
        }
    }

    fn open_index(&mut self) {
        if self.index.is_some() {
            return;
        }
        let path = self.config_path.with_file_name("commands.sqlite");
        let Ok(index) = CommandIndex::open(&path).inspect_err(|err| {
            tracing::warn!("command index off: {err}");
            self.index_pending.clear();
        }) else {
            return;
        };
        for (id, event) in self.index_pending.drain(..) {
            index.ingest(id, &event);
        }
        if let Some(home) = std::env::var_os("HOME") {
            index.import_zsh_history(PathBuf::from(home).join(".zsh_history"));
        }
        self.index = Some(index);
    }

    fn jump(&mut self, previous: bool) {
        let anchor = self.prompt_at;
        let Some(slot) = self.slot_mut() else {
            return;
        };
        let (lines, cursor, offset, history) = slot.pane.with_terminal(|terminal| {
            let prompts = terminal.prompts();
            let lines: Vec<i32> = prompts.into_iter().map(|(line, _)| line).collect();
            let term = terminal.term();
            (
                lines,
                term.grid().cursor.point.line.0,
                term.grid().display_offset(),
                term.grid().history_size(),
            )
        });
        let Some(index) = prompts::step(&lines, anchor, cursor, previous) else {
            return;
        };
        let line = lines[index];
        slot.pane.with_terminal(|terminal| {
            terminal
                .term_mut()
                .scroll_display(prompts::scroll_delta(offset, history, line));
        });
        sync(slot);
        self.prompt_at = Some(index);
    }

    fn copy_output(&mut self) -> Task<Message> {
        let Some(slot) = self.slot_mut() else {
            return Task::none();
        };
        let text = slot.pane.with_terminal(|terminal| {
            let prompts = terminal.prompts();
            let found = prompts::last_output(terminal.term(), &prompts);
            if let Some((_, start, end)) = &found {
                prompts::select_lines(terminal.term_mut(), *start, *end);
            }
            found.map(|(text, _, _)| text)
        });
        sync(slot);
        match text.filter(|text| !text.is_empty()) {
            Some(text) => clipboard::write(text),
            None => Task::none(),
        }
    }

    fn slot(&self) -> Option<&Slot> {
        self.slots.get(&self.desk.focused_id())
    }

    fn slot_mut(&mut self) -> Option<&mut Slot> {
        let id = self.desk.focused_id();
        self.slots.get_mut(&id)
    }

    fn focus_id(&mut self, id: u64) {
        let pane = self
            .desk
            .tab()
            .grid
            .iter()
            .find(|(_, slot)| **slot == id)
            .map(|(pane, _)| *pane);
        if let Some(pane) = pane {
            self.desk.tab_mut().focus = pane;
        }
    }

    /// The label on a tab: the user's name, else a remote host, else the program's
    /// title, else the folder.
    fn tab_label(&self, index: usize) -> String {
        let tab = &self.desk.tabs[index];
        if let Some(name) = &tab.name {
            return name.clone();
        }
        let Some(id) = tab.grid.get(tab.focus).copied() else {
            return "grammi".into();
        };
        let Some(slot) = self.slots.get(&id) else {
            return "grammi".into();
        };
        if let Some(host) = &slot.host {
            return host.clone();
        }
        if !slot.title.is_empty() && slot.title != "grammi" {
            return slot.title.clone();
        }
        if let Some(name) = slot.cwd.as_ref().and_then(|path| path.file_name()) {
            return name.to_string_lossy().into_owned();
        }
        "grammi".into()
    }

    /// The git status of this tab's focused pane.
    fn tab_git(&self, index: usize) -> Option<&GitStatus> {
        let tab = &self.desk.tabs[index];
        self.slots.get(tab.grid.get(tab.focus)?)?.git.as_ref()
    }

    /// The tabs the sidebar lists: those whose label or branch has the search text in it.
    fn shown_tabs(&self) -> Vec<usize> {
        (0..self.desk.tabs.len())
            .filter(|&index| {
                let branch = self.tab_git(index).map_or("", |git| git.branch.as_str());
                tab_matches(&self.tab_query, &[&self.tab_label(index), branch])
            })
            .collect()
    }

    /// Close the name box. `save` keeps what was typed; an empty name brings back the
    /// automatic title.
    fn end_rename(&mut self, save: bool) {
        let Some(index) = self.renaming.take().and_then(|id| self.desk.tab_of(id)) else {
            return;
        };
        if save {
            let text = self.rename_text.trim().to_owned();
            self.desk.tabs[index].name = (!text.is_empty()).then_some(text);
        }
    }

    /// The focused pane of this tab was started with ssh, or a remote OSC 7 arrived.
    fn tab_remote(&self, index: usize) -> bool {
        let tab = &self.desk.tabs[index];
        tab.grid
            .get(tab.focus)
            .copied()
            .is_some_and(|id| self.slots.get(&id).is_some_and(|slot| slot.host.is_some()))
    }

    fn start_shell(
        &self,
        tx: &UnboundedSender<Message>,
        id: u64,
        cwd: Option<PathBuf>,
        output: Option<Arc<AtomicU64>>,
    ) -> std::io::Result<Pane> {
        self.spawn_pane(
            tx,
            id,
            self.config.shell.program.clone(),
            vec!["-l".into()],
            self.config.shell.integration,
            cwd,
            output,
        )
    }

    /// `integration` is for zsh. ssh is `/usr/bin/ssh` with the host as its only argument,
    /// so the user's keys, agent and config are used and we never speak the protocol.
    #[allow(clippy::too_many_arguments)]
    fn spawn_pane(
        &self,
        tx: &UnboundedSender<Message>,
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        integration: bool,
        cwd: Option<PathBuf>,
        output: Option<Arc<AtomicU64>>,
    ) -> std::io::Result<Pane> {
        let sink: EventSink = {
            let tx = tx.clone();
            Arc::new(move |event| {
                if let Some(output) = &output {
                    output.fetch_add(1, Ordering::Relaxed);
                }
                let _ = tx.unbounded_send(Message::Pane(id, event));
            })
        };
        Pane::spawn(
            PaneConfig {
                program,
                args,
                cwd,
                size: PaneConfig::default().size,
                scrollback_lines: self.config.terminal.scrollback_lines,
                cursor: cursor_style(&self.config.cursor),
                shell_integration: integration,
                env: Vec::new(),
            },
            sink,
        )
    }

    /// A new tab, or a split to the right of the focused pane. The host is the title
    /// immediately; a later OSC 7 from the server can replace it.
    fn open_ssh(&mut self, host: String, split: bool) -> Task<Message> {
        let id = self.next_id;
        self.next_id += 1;
        let Some(tx) = self.events() else {
            return Task::none();
        };
        match self.spawn_pane(
            &tx,
            id,
            PathBuf::from("/usr/bin/ssh"),
            vec![host.clone()],
            false,
            None,
            None,
        ) {
            Ok(pane) => {
                self.insert_slot(id, pane, None);
                if let Some(slot) = self.slots.get_mut(&id) {
                    slot.host = Some(host);
                }
                if split {
                    self.desk.split(Axis::Vertical, id);
                } else {
                    self.desk.new_tab(id);
                }
            }
            Err(err) => tracing::error!("cannot start ssh: {err}"),
        }
        Task::none()
    }

    fn insert_slot(&mut self, id: u64, pane: Pane, cwd: Option<PathBuf>) {
        self.slots.insert(
            id,
            Slot {
                pane,
                snapshot: Snapshot::default(),
                size: PaneConfig::default().size,
                title: "grammi".into(),
                cwd,
                host: None,
                failed: Vec::new(),
                git: None,
                git_asked: 0,
                prompting: false,
            },
        );
        self.share_palette();
    }

    fn spawn(&mut self, tx: UnboundedSender<Message>) -> Task<Message> {
        let output = Arc::new(AtomicU64::new(0));
        match self.start_shell(&tx, 1, None, Some(output.clone())) {
            Ok(pane) => self.insert_slot(1, pane, None),
            Err(err) => {
                tracing::error!("cannot start the shell: {err}");
                return iced::exit();
            }
        }
        if self.args.screenshot.is_some() || !self.args.script.is_empty() {
            script::run(std::mem::take(&mut self.args.script), tx, output);
        }
        Task::none()
    }

    /// A shell in the focused pane's folder, in a new tab or in a split of that pane.
    fn open_shell(&mut self, split: Option<Axis>) -> Task<Message> {
        let cwd = self.slot().and_then(|slot| slot.cwd.clone());
        let id = self.next_id;
        self.next_id += 1;
        let Some(tx) = self.events() else {
            return Task::none();
        };
        match self.start_shell(&tx, id, cwd.clone(), None) {
            Ok(pane) => {
                self.insert_slot(id, pane, cwd);
                match split {
                    Some(axis) => self.desk.split(axis, id),
                    None => self.desk.new_tab(id),
                }
            }
            Err(err) => tracing::error!("cannot start a shell: {err}"),
        }
        Task::none()
    }

    /// Close the pane of shell `id`. Its `Exited` arrives after the pane is gone and closes nothing.
    fn close(&mut self, id: u64) -> Task<Message> {
        let closed = self.desk.close(id);
        self.closed(closed)
    }

    /// Drop the shells the desk let go of. Quit after the last tab.
    fn closed(&mut self, closed: Option<layout::Closed>) -> Task<Message> {
        match closed {
            Some(layout::Closed::Shells(ids)) => {
                for id in ids {
                    self.slots.remove(&id);
                }
                Task::none()
            }
            Some(layout::Closed::Last) => iced::exit(),
            None => Task::none(),
        }
    }

    /// The channel `new` created. Stored so later tabs can send on it.
    fn events(&self) -> Option<UnboundedSender<Message>> {
        INBOX_TX.lock().unwrap().clone()
    }

    fn view(&self) -> Element<'_, Message> {
        let padding = self.config.window.padding;
        let terminal = container(self.grid())
            .padding(Padding::new(padding))
            .height(Fill);
        let mut parts = Vec::new();
        if let Some(find) = &self.find {
            parts.push(find_bar(find, padding));
        }
        parts.push(terminal.into());
        if let Some(text) = &self.pending_paste {
            parts.push(paste_bar(text, padding));
        }
        if let Some(error) = &self.error {
            parts.push(notice(error, padding, &self.look));
        }
        // The sidebar comes before the terminal, so a key its text boxes take is captured
        // before the terminal sees it.
        let main = column(parts).padding(Padding {
            top: TITLE_BAR,
            ..Padding::ZERO
        });
        let body = row![self.sidebar(), main];
        match &self.palette {
            Some(palette) => {
                Stack::with_children([body.into(), palette::view(palette, &self.look)])
                    .width(Fill)
                    .height(Fill)
                    .into()
            }
            None => body.into(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            Subscription::run(channel),
            keyboard::listen().filter_map(shortcut),
            config::watch(self.config_path.clone()).map(|update| match update {
                config::Update::Config(config) => Message::Config(config),
                config::Update::Theme => Message::Theme,
            }),
            iced::system::theme_changes().map(Message::SystemTheme),
        ];
        if self.palette.is_some() {
            subscriptions.push(keyboard::listen().filter_map(palette_key));
        }
        if self.renaming.is_some() || !self.tab_query.is_empty() {
            subscriptions.push(iced::event::listen_with(escape));
        }
        let blinking = self.focused
            && self
                .slot()
                .is_some_and(|slot| slot.snapshot.cursor.is_some_and(|cursor| cursor.blinking));
        if blinking {
            subscriptions.push(Subscription::run(blink));
        }
        let waiting = self.latency.as_ref().is_some_and(bench::Latency::waiting);
        if self.has_output && (self.args.bench_startup || waiting) {
            subscriptions.push(window::frames().map(Message::Frame));
        }
        if self.has_output && self.latency.is_some() {
            subscriptions.push(Subscription::run(probes));
        }
        Subscription::batch(subscriptions)
    }

    fn title(&self) -> String {
        self.tab_label(self.desk.current)
    }

    fn grid(&self) -> Element<'_, Message> {
        let dim = self.config.window.dim_inactive_panes;
        let focus = self.desk.tab().focus;
        pane_grid::PaneGrid::new(&self.desk.tab().grid, |pane, id, _maximized| {
            let Some(slot) = self.slots.get(id) else {
                return pane_grid::Content::new(text(""));
            };
            let active = pane == focus;
            let pill = slot.git.as_ref().filter(|_| slot.prompting).map(|git| {
                let (ink, fill) = git_colors(git, &self.look.theme);
                terminal::Pill {
                    label: git_label(git),
                    ink,
                    fill,
                }
            });
            pane_grid::Content::new(terminal::View::new(
                *id,
                active,
                dim && !active,
                &slot.snapshot,
                slot.size,
                self.scale,
                self.focused && active,
                self.palette.is_none(),
                &slot.failed,
                pill,
                self.settings,
                &self.look,
            ))
        })
        .spacing(1)
        .on_resize(8, Message::SplitResize)
        .into()
    }

    /// The tabs as a list down the left: a search box under the traffic lights, one row per
    /// tab that matches it, and a row that opens a new tab.
    fn sidebar(&self) -> Element<'_, Message> {
        let theme = &self.look.theme;
        let bar = mix(theme.background, theme.foreground, 0.045);
        let search = text_input("Search tabs", &self.tab_query)
            .id(Id::new("tab_search"))
            .on_input(Message::TabQuery)
            .on_submit(Message::TabGo)
            .padding([4, 8])
            .size(13);
        let mut rows = self.tab_rows();
        rows.push(
            tab_press(
                "+ New tab",
                rgb(theme.ansi[8]),
                Message::Action(Action::NewTab),
            )
            .padding([4, 8])
            .into(),
        );
        container(column![search, scrollable(column(rows).spacing(2)).height(Fill)].spacing(8))
            .width(SIDEBAR)
            .height(Fill)
            // The traffic lights sit in the merged title bar above.
            .padding(Padding {
                top: TITLE_BAR + 4.0,
                right: 8.0,
                bottom: 8.0,
                left: 8.0,
            })
            .style(move |_| container::Style {
                background: Some(bar.into()),
                ..container::Style::default()
            })
            .into()
    }

    /// One row per listed tab: the label, with the branch pill under it. Pressing a row selects
    /// its tab, dragging it reorders, and a double-click opens the name box in its place.
    fn tab_rows(&self) -> Vec<Element<'_, Message>> {
        let theme = &self.look.theme;
        let (ink, quiet, chip) = (
            rgb(theme.foreground),
            rgb(theme.ansi[8]),
            mix(theme.background, theme.foreground, 0.08),
        );
        let renamed = self.renaming.and_then(|id| self.desk.tab_of(id));
        let mut rows = Vec::new();
        for index in self.shown_tabs() {
            let current = index == self.desk.current;
            let body: Element<_> = if renamed == Some(index) {
                text_input("Name", &self.rename_text)
                    .id(Id::new("rename"))
                    .on_input(Message::RenameText)
                    .on_submit(Message::RenameSubmit)
                    .padding([2, 4])
                    .size(13)
                    .into()
            } else {
                let mut line = Vec::new();
                if self.tab_remote(index) {
                    line.push(text("●").size(9).color(rgb(theme.ansi[4])).into());
                }
                let label = text(self.tab_label(index))
                    .size(13)
                    .color(if current { ink } else { quiet })
                    .wrapping(Wrapping::None);
                line.push(container(label).width(Fill).clip(true).into());
                if self.hover == Some(index) {
                    line.push(tab_press("×", quiet, Message::CloseTab(index)).into());
                }
                let mut lines = vec![
                    row(line)
                        .spacing(4)
                        .align_y(iced::alignment::Vertical::Center)
                        .into(),
                ];
                if let Some(git) = self.tab_git(index) {
                    let (ink, fill) = git_colors(git, theme);
                    let label = text(git_label(git))
                        .size(11)
                        .color(ink)
                        .wrapping(Wrapping::None);
                    lines.push(
                        container(label)
                            .padding([1, 6])
                            .clip(true)
                            .style(move |_| container::Style {
                                background: Some(fill.into()),
                                border: iced::border::rounded(8),
                                ..container::Style::default()
                            })
                            .into(),
                    );
                }
                column(lines).spacing(3).into()
            };
            let fill = current.then_some(chip);
            rows.push(
                mouse_area(container(body).width(Fill).padding([4, 8]).style(move |_| {
                    container::Style {
                        background: fill.map(Into::into),
                        border: iced::border::rounded(6),
                        ..container::Style::default()
                    }
                }))
                .on_press(Message::TabDrag(index))
                .on_enter(Message::TabHover(Some(index)))
                .on_exit(Message::TabLeave(index))
                .on_move(move |_| Message::TabEnter(index))
                .on_release(Message::TabDrop)
                .on_double_click(Message::Action(Action::Rename))
                .into(),
            );
        }
        rows
    }

    fn style(&self, _theme: &iced::Theme) -> iced::theme::Style {
        let fallback = self.look.theme.colors();
        let colors = self
            .slot()
            .map(|slot| slot.snapshot.colors)
            .unwrap_or(fallback);
        let named = |name| terminal::color(AnsiColor::Named(name), &colors, &self.look.theme);
        iced::theme::Style {
            background_color: named(NamedColor::Background),
            text_color: named(NamedColor::Foreground),
        }
    }
}

/// Copy the snapshot, then which visible rows failed.
fn sync(slot: &mut Slot) {
    slot.pane.update_snapshot(&mut slot.snapshot);
    let offset = slot.snapshot.display_offset as i32;
    let rows = slot.snapshot.rows.len() as i32;
    let prompts = slot.pane.with_terminal(|terminal| terminal.prompts());
    slot.failed = prompts::failed_rows(&prompts, offset, rows);
}

/// Ask git about the slot's folder on a thread. The answer is a [`Message::Git`].
// shortcut: one git process per prompt; skip a prompt while one is still running if a
// huge repository makes them pile up.
fn ask_git(id: u64, slot: &mut Slot) {
    slot.git_asked += 1;
    let asked = slot.git_asked;
    // A folder on another host is not on this disk.
    let Some(dir) = slot.cwd.clone().filter(|_| slot.host.is_none()) else {
        slot.git = None;
        return;
    };
    let Some(tx) = INBOX_TX.lock().unwrap().clone() else {
        return;
    };
    std::thread::spawn(move || {
        let git = grammi_features::git_status(&dir);
        let _ = tx.unbounded_send(Message::Git(id, asked, git));
    });
}

/// `main`, `main*` with changes, `main* ↑1 ↓2` against the upstream.
fn git_label(git: &GitStatus) -> String {
    let mut label = git.branch.clone();
    if git.dirty {
        label.push('*');
    }
    if git.ahead > 0 {
        label += &format!(" ↑{}", git.ahead);
    }
    if git.behind > 0 {
        label += &format!(" ↓{}", git.behind);
    }
    label
}

/// Ink and fill of the branch pill: green when clean, yellow with changes, on a tint of itself.
fn git_colors(git: &GitStatus, theme: &Theme) -> (iced::Color, iced::Color) {
    let color = theme.ansi[if git.dirty { 3 } else { 2 }];
    (rgb(color), mix(theme.background, color, 0.2))
}

fn settings(config: &Config) -> Settings {
    Settings {
        option_as_meta: config.terminal.option_as_meta,
        copy_on_select: config.terminal.copy_on_select,
        confirm_multiline_paste: config.terminal.confirm_multiline_paste,
    }
}

fn find_bar(find: &Find, padding: f32) -> Element<'_, Message> {
    let input = text_input("Find", &find.query)
        .id(Id::new("find"))
        .on_input(Message::FindQuery)
        .on_submit(Message::FindStep(true))
        .padding(4)
        .width(Fill);
    let mark = if find.regex { ".*" } else { "abc" };
    let mut items = vec![
        input.into(),
        button(text(mark)).on_press(Message::FindRegex).into(),
        button(text("Next"))
            .on_press(Message::FindStep(true))
            .into(),
        button(text("Previous"))
            .on_press(Message::FindStep(false))
            .into(),
    ];
    if find.bad {
        items.push(text("bad regex").size(12).into());
    }
    row(items).padding([4.0, padding]).spacing(6).into()
}

fn paste_bar(body: &str, padding: f32) -> Element<'_, Message> {
    let n = body
        .split('\n')
        .filter(|line| !line.is_empty())
        .count()
        .max(1);
    let word = if n == 1 { "line" } else { "lines" };
    row![
        text(format!("Paste {n} {word}?")),
        button(text("Paste")).on_press(Message::PasteAnswer(true)),
        button(text("Cancel")).on_press(Message::PasteAnswer(false)),
    ]
    .padding([4.0, padding])
    .spacing(8)
    .into()
}

/// A one-line notice. shortcut: plain red bar; style it with the theme when tabs land (M4).
fn notice<'a>(error: &'a str, padding: f32, look: &'a Look) -> Element<'a, Message> {
    let (bar, ink) = (look.theme.ansi[1], look.theme.background);
    container(text(error).font(look.font).size(12))
        .padding([4.0, padding])
        .width(Fill)
        .style(move |_| container::Style {
            background: Some(rgb(bar).into()),
            text_color: Some(rgb(ink)),
            ..container::Style::default()
        })
        .into()
}

/// The font `config` asks for, `zoom` points larger; the theme is picked by `select_theme`.
fn look(config: &Config, zoom: f32) -> Look {
    // shortcut: leaks the family name (a few bytes) per config load; intern it if reloads get frequent.
    let family: &'static str = Box::leak(config.font.family.clone().into_boxed_str());
    Look {
        font: terminal::font(family),
        font_size: (config.font.size + zoom).clamp(config::FONT_SIZES.0, config::FONT_SIZES.1),
        line_height: config.font.line_height,
        theme: Theme::default(),
        cursor_on: true,
    }
}

fn rgb(c: grammi_core::alacritty_terminal::vte::ansi::Rgb) -> iced::Color {
    iced::Color::from_rgb8(c.r, c.g, c.b)
}

/// `toward` mixed into `from` by `amount` (0 is `from`, 1 is `toward`).
fn mix(
    from: grammi_core::alacritty_terminal::vte::ansi::Rgb,
    toward: grammi_core::alacritty_terminal::vte::ansi::Rgb,
    amount: f32,
) -> iced::Color {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) / 255.0;
    iced::Color::from_rgb(
        channel(from.r, toward.r),
        channel(from.g, toward.g),
        channel(from.b, toward.b),
    )
}

/// A borderless tab control in `color`.
fn tab_press<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    color: iced::Color,
    message: Message,
) -> iced::widget::Button<'a, Message> {
    // No vertical padding: the × that shows on hover must not make its row taller.
    button(text(label).size(13))
        .padding([0, 4])
        .style(move |_theme, _status| button::Style {
            text_color: color,
            background: None,
            ..button::Style::default()
        })
        .on_press(message)
}

fn cursor_style(cursor: &config::Cursor) -> CursorStyle {
    CursorStyle {
        shape: match cursor.style {
            config::CursorStyle::Block => CursorShape::Block,
            config::CursorStyle::Bar => CursorShape::Beam,
            config::CursorStyle::Underline => CursorShape::Underline,
        },
        blinking: cursor.blink,
    }
}

/// Keys the palette handles itself. Command shortcuts stay with [`shortcut`].
fn palette_key(event: keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if modifiers.command() || modifiers.control() || modifiers.alt() {
        return None;
    }
    match key.as_ref() {
        keyboard::Key::Named(Named::Escape) => Some(Message::PaletteClose),
        keyboard::Key::Named(Named::ArrowUp) => Some(Message::PaletteMove(-1)),
        keyboard::Key::Named(Named::ArrowDown) => Some(Message::PaletteMove(1)),
        keyboard::Key::Named(Named::Enter) if modifiers.shift() => Some(Message::PaletteSplit),
        _ => None,
    }
}

/// Esc, including one a text box took to drop its focus, so it also closes the name box.
fn escape(event: iced::Event, _: iced::event::Status, _: window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(Named::Escape),
            ..
        }) => Some(Message::Escape),
        _ => None,
    }
}

/// `query` is in one of `fields`, ignoring case and the spaces around it.
fn tab_matches(query: &str, fields: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    fields
        .iter()
        .any(|field| field.to_lowercase().contains(&query))
}

/// The action for a key press the terminal left alone: the Cmd shortcuts.
// shortcut: fixed bindings; make them configurable with the palette's actions in M5.
fn shortcut(event: keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if !modifiers.command() {
        return None;
    }
    if modifiers.alt() {
        let direction = match key.as_ref() {
            keyboard::Key::Named(Named::ArrowLeft) => Direction::Left,
            keyboard::Key::Named(Named::ArrowRight) => Direction::Right,
            keyboard::Key::Named(Named::ArrowUp) => Direction::Up,
            keyboard::Key::Named(Named::ArrowDown) => Direction::Down,
            _ => return None,
        };
        return Some(Message::Action(Action::Focus(direction)));
    }
    if modifiers.shift() && matches!(key.as_ref(), keyboard::Key::Named(Named::Enter)) {
        return Some(Message::Action(Action::ZoomPane));
    }
    if !modifiers.alt() && !modifiers.shift() {
        let jump = match key.as_ref() {
            keyboard::Key::Named(Named::ArrowUp) => Some(Action::PromptPrev),
            keyboard::Key::Named(Named::ArrowDown) => Some(Action::PromptNext),
            _ => None,
        };
        if let Some(action) = jump {
            return Some(Message::Action(action));
        }
    }
    let keyboard::Key::Character(c) = key.as_ref() else {
        return None;
    };
    let action = match c {
        "t" if !modifiers.shift() => Action::NewTab,
        "w" if !modifiers.shift() => Action::Close,
        "d" if modifiers.shift() => Action::SplitDown,
        "d" => Action::SplitRight,
        "[" if modifiers.shift() => Action::TabPrev,
        "]" if modifiers.shift() => Action::TabNext,
        "r" if modifiers.shift() => Action::Rename,
        // As in Chrome.
        "a" if modifiers.shift() => Action::SearchTabs,
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => Action::Tab(c.as_bytes()[0] - b'0'),
        "c" if modifiers.shift() => Action::CopyOutput,
        "c" if !modifiers.shift() => Action::Copy,
        "k" if !modifiers.shift() => Action::Palette,
        "v" if !modifiers.shift() => Action::Paste,
        "f" if !modifiers.shift() && !modifiers.alt() => Action::Find,
        "=" | "+" => Action::ZoomIn,
        "-" => Action::ZoomOut,
        "0" => Action::ZoomReset,
        "," => Action::OpenConfig,
        _ => return None,
    };
    modifiers.command().then_some(Message::Action(action))
}

fn blink() -> impl Stream<Item = Message> {
    ticks(|| Message::Blink, BLINK)
}

fn probes() -> impl Stream<Item = Message> {
    ticks(|| Message::Probe, Duration::from_millis(100))
}

/// `message()` every `period` while subscribed. The thread ends at the first tick after.
fn ticks(message: fn() -> Message, period: Duration) -> impl Stream<Item = Message> {
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        while tx.unbounded_send(message()).is_ok() {
            std::thread::sleep(period);
        }
    });
    rx
}

/// The receiving end of the app's channel, until [`channel`] takes it.
static INBOX: Mutex<Option<UnboundedReceiver<Message>>> = Mutex::new(None);
/// Kept so a new tab or split can send pane events on the same channel.
static INBOX_TX: Mutex<Option<UnboundedSender<Message>>> = Mutex::new(None);

fn local_host() -> Option<String> {
    use std::sync::OnceLock;
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| {
        let out = std::process::Command::new("/bin/hostname").output().ok()?;
        String::from_utf8(out.stdout)
            .ok()
            .map(|name| name.trim().to_owned())
    })
    .clone()
}

/// The channel into the app: the pane's event sink and the script runner send through
/// it, from before the window exists. No polling: idle means asleep.
fn channel() -> impl Stream<Item = Message> {
    stream::iter(INBOX.lock().unwrap().take()).flatten()
}

fn write_png(path: &Path, shot: &window::Screenshot) -> Result<(), png::EncodingError> {
    let file = BufWriter::new(File::create(path)?);
    let mut encoder = png::Encoder::new(file, shot.size.width, shot.size.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&shot.rgba)?;
    writer.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_debug_flags() {
        let parsed = args(&["--bench-startup", "--screenshot", "out.png"]).unwrap();
        assert!(parsed.bench_startup);
        assert_eq!(parsed.screenshot, Some(PathBuf::from("out.png")));
        assert!(args(&["--screenshot"]).is_err());
        assert!(args(&["--script", "/nonexistent/script.txt"]).is_err());
        assert!(parsed.unattended());
        assert!(args(&["--bench-latency"]).unwrap().unattended());
        assert!(!args(&["--focused"]).unwrap().unattended());
        let scripted = Args {
            script: vec![script::Step::Sleep(Duration::from_millis(1))],
            ..Args::default()
        };
        assert!(scripted.unattended());
    }

    #[test]
    fn the_git_label_marks_changes_and_distance() {
        let mut git = GitStatus {
            branch: "main".into(),
            ..GitStatus::default()
        };
        assert_eq!(git_label(&git), "main");
        (git.dirty, git.ahead, git.behind) = (true, 1, 2);
        assert_eq!(git_label(&git), "main* ↑1 ↓2");
    }

    #[test]
    fn tab_search_ignores_case_and_finds_the_branch() {
        assert!(tab_matches("", &["zsh", ""]));
        assert!(tab_matches(" GRAM ", &["grammi", ""]));
        assert!(tab_matches("feat", &["zsh", "feature/x"]));
        assert!(!tab_matches("vim", &["zsh", "main"]));
    }
}
