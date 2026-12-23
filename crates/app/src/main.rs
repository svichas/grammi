//! `grammi`: the iced app (window, tabs, splits, rendering, input, config).
//!
//! Debug flags: `--bench-startup` exits once the first frame with shell output
//! is drawn; `--screenshot <path> [--script <file>]` types the script, waits for
//! the output to settle, saves a PNG of the window and exits; `--focused` draws as
//! if the window had keyboard focus, without taking it; `--bench-latency` reports
//! keypress-to-frame latency (see `bench`). Those runs keep the window hidden.

mod actions;
mod bench;
mod config;
mod layout;
mod palette;
mod panels;
mod prompts;
mod script;
mod sidebar;
mod terminal;
mod theme;
mod ui;
#[cfg(test)]
mod ui_tests;

use std::collections::HashMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::theme::Mode;
use iced::widget::operation::{focus, select_all};
use iced::widget::pane_grid::{self, Axis};
use iced::widget::{Stack, container, row, text};
use iced::{
    Element, Event, Fill, Font, Padding, Size, Subscription, Task, keyboard, mouse, window,
};
use tracing_subscriber::EnvFilter;

use actions::Action;
use config::Config;
use terminal::Look;
use theme::Theme;
use ui::{Ease, Paint, Watch, mix, rgb};

/// Half a blink period.
const BLINK: Duration = Duration::from_millis(530);
/// Size of a new window, in logical pixels.
const WINDOW: Size = Size::new(900.0, 600.0);
/// Height of the merged title bar. The terminal and the tab list start below it.
const TITLE_BAR: f32 = 32.0;
/// Two presses on the title bar this close together are a double-click, as in iced's widgets.
const DOUBLE_CLICK: Duration = Duration::from_millis(300);
/// How many closed tabs can be reopened.
const REOPEN: usize = 20;
/// San Francisco, the font of macOS itself, for everything around the terminal.
const UI_FONT: Font = Font::with_name(".SF NS");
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

    let new = move || App::new(args.clone(), config::path());
    let app = iced::application(new, App::update, App::view);
    FONTS
        .into_iter()
        .chain([ui::ICONS])
        .fold(app, |app, font| app.font(font))
        .default_font(UI_FONT)
        .title(App::title)
        .subscription(App::subscription)
        .style(App::style)
        .window(window::Settings {
            size: WINDOW,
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

struct App {
    args: Args,
    config: Config,
    config_path: PathBuf,
    settings: Settings,
    look: Look,
    /// The system appearance, for `theme = "auto"`.
    mode: Mode,
    /// A config or theme error, shown until the next good save, or a shell that did not start.
    error: Option<String>,
    slots: HashMap<u64, Slot>,
    desk: layout::Desk,
    next_id: u64,
    sidebar: sidebar::Sidebar,
    /// The tabs closed last, to reopen.
    gone: Vec<Gone>,
    /// A shell in the tab whose name box is open. The tab is found by it, so the box stays
    /// with its tab when tabs move or close.
    renaming: Option<u64>,
    rename_text: String,
    /// The tab search box. The sidebar lists only the tabs that match it.
    tab_query: String,
    scale: f32,
    /// Height of the window, in logical pixels.
    high: f32,
    /// The window has keyboard focus.
    focused: bool,
    /// For the benchmarks: the shell's first output reached the snapshot.
    has_output: bool,
    /// `--bench-latency` state.
    latency: Option<bench::Latency>,
    /// Cmd+F. `None` hides the panel.
    find: Option<Find>,
    /// The find box has the keyboard, as far as we know: iced does not report a click into it,
    /// only what is typed. Esc closes the panel then, and goes to the program otherwise.
    finding: bool,
    /// A multi-line paste waiting for confirmation, and the shell it is for.
    pending_paste: Option<(u64, String)>,
    /// The list of shortcuts is open.
    sheet: bool,
    /// Opened after the first frame, so startup does not wait on SQLite.
    index: Option<CommandIndex>,
    /// Shell events that arrived before the index was opened.
    index_pending: Vec<(u64, ShellEvent)>,
    imported: bool,
    palette: Option<palette::Palette>,
    finder: Option<Finder>,
    /// Prompt last jumped to, so the next jump continues from there.
    prompt_at: Option<usize>,
    /// The time of this update. Everything that moves is drawn as of it.
    now: Instant,
    /// The last press on the title bar, unless it was a double-click.
    strip: Option<Instant>,
    /// macOS asks for less motion.
    calm: bool,
    entering: Entering,
}

/// How far each panel over the terminal has come in, 0 to 1.
#[derive(Default)]
struct Entering {
    find: Ease,
    error: Ease,
    paste: Ease,
    palette: Ease,
    sheet: Ease,
}

/// The find panel.
#[derive(Default)]
struct Find {
    query: String,
    regex: bool,
    /// What is wrong with the query, if anything.
    note: &'static str,
}

/// What it takes to open a closed tab again.
struct Gone {
    name: Option<String>,
    cwd: Option<PathBuf>,
    ssh: Option<String>,
}

/// What happened in a tab nobody is looking at. A later one wins over those before it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Mark {
    Running,
    Done,
    Failed,
    Bell,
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
    /// The host the palette opened this pane for.
    ssh: Option<String>,
    /// Viewport rows of commands that exited non-zero.
    failed: Vec<usize>,
    /// The repository `cwd` is in, as of the last prompt.
    git: Option<GitStatus>,
    /// Counts the questions put to git, so a late answer to an old one is dropped.
    git_asked: u64,
    /// The shell is waiting at a prompt (OSC 133 B, until C).
    prompting: bool,
    /// A command is running (OSC 133 C, until D).
    running: bool,
    /// What happened here while its tab was not in front.
    mark: Option<Mark>,
    /// How far the pane steps back behind the focused one, 0 to 1.
    shade: Ease,
    /// The part of a line, 0 to 1, that the view is below `snapshot.display_offset`.
    up: f32,
    /// A scroll that is still going: the lines left as of the last frame, easing to 0. What is
    /// left and not where it ends, because output moves the lines meanwhile.
    left: f32,
    glide: Ease,
}

/// Where a view `offset` lines back and `up` of a line down from there is after moving `by`
/// lines back, given as those two again.
fn travel(offset: usize, up: f32, by: f32, history: usize) -> (usize, f32) {
    let by = by - up;
    // Rounded up, so a view between two lines counts as scrolled back and output keeps it there.
    let lines = by.ceil();
    match offset.checked_add_signed(lines as isize) {
        None | Some(0) => (0, 0.0),
        Some(to) if to > history => (history, 0.0),
        Some(to) => (to, lines - by),
    }
}

impl Slot {
    /// Move the view back by `lines`, parts of a line included.
    fn scroll(&mut self, lines: f32) {
        let (from, history) = (self.snapshot.display_offset, self.snapshot.history_size);
        let (to, up) = travel(from, self.up, lines, history);
        self.up = up;
        if to != from {
            let delta = Scroll::Delta(to as i32 - from as i32);
            self.pane
                .with_terminal(|terminal| terminal.term_mut().scroll_display(delta));
            sync(self);
        }
    }

    /// Move the view back by `lines` more, easing.
    fn glide(&mut self, lines: f32, motion: bool, now: Instant) {
        self.left += lines;
        self.glide = Ease::at(self.left);
        self.glide.go(0.0, motion, now);
        self.advance(now);
    }

    /// Ease to the view that is `offset` lines back.
    fn glide_to(&mut self, offset: usize, motion: bool, now: Instant) {
        self.left = offset as f32 - (self.snapshot.display_offset as f32 - self.up);
        self.glide(0.0, motion, now);
    }

    /// Take a scroll that is still going as far as it should be by `now`.
    fn advance(&mut self, now: Instant) {
        let left = self.glide.get(now);
        self.scroll(self.left - left);
        self.left = left;
        // Many small steps do not add up exactly. End on the line it was meant for.
        let off = self.up - self.up.round();
        if left == 0.0 && off.abs() < 0.01 {
            self.scroll(off);
        }
    }

    /// Stay where the view is now.
    fn halt(&mut self) {
        (self.left, self.glide) = (0.0, Ease::default());
    }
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
    /// The trackpad: move the view by this many lines, parts of a line included. Positive is
    /// back into the scrollback.
    Scroll(f32),
    /// The wheel outside mouse reporting, or a page key: arrow keys on the alternate screen,
    /// else the view eases by this many lines.
    Glide(f32),
    Resize(u64, PaneSize),
    /// A divider moved.
    SplitResize(pane_grid::ResizeEvent),
    /// The pointer went down in this shell.
    Focus(u64),
    /// The pointer is on this tab's row. Tabs go by [`layout::Tab::id`] here and below.
    TabHover(u64),
    /// The pointer left this tab's row. Rows report it in any order around the next
    /// row's [`Message::TabHover`], so it clears only its own row.
    TabLeave(u64),
    TabPress(u64),
    /// The pointer is at this height in the window, with a tab's row pressed.
    TabMove(f32),
    TabDrop,
    CloseTab(u64),
    RenameText(String),
    RenameSubmit,
    TabQuery(String),
    /// Enter in the tab search: go to the first match.
    TabGo,
    /// Esc outside the panels: drops a rename, else clears the tab search.
    Escape,
    /// The title bar was pressed: the window follows the pointer.
    /// A press on the title bar.
    Strip,
    Scale(f32),
    /// The window has this height now.
    High(f32),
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
    /// The multi-line paste question: paste, or drop it.
    PasteAnswer(bool),
    FindQuery(String),
    /// Next (`true`) or previous match.
    FindStep(bool),
    FindRegex,
    FindClose,
    ErrorClose,
    PaletteQuery(String),
    /// Move the palette selection by this many rows.
    PaletteMove(i32),
    /// The wheel over the palette, in rows up.
    PaletteScroll(f32),
    /// A press on the panel took the keyboard from its search box: give it back.
    PaletteFocus,
    /// Enter. With Shift (`true`) a host opens in a split instead of a tab.
    PaletteGo(bool),
    /// Choose the row at this index in the visible list.
    PalettePick(usize),
    PaletteClose,
    /// The fuzzy matcher has new results.
    FinderReady,
    /// Open the command index now that the first frame has been drawn.
    IndexReady,
    SystemTheme(Mode),
    /// macOS's Reduce Motion setting.
    Calm(bool),
    /// A frame is due and something is still moving.
    Tick,
    /// `--script` typed everything and the output settled.
    ScriptDone,
    /// A frame started at this time (benchmarks only).
    Frame(std::time::Instant),
    /// Time to type the next `--bench-latency` key.
    Probe,
}

impl App {
    fn new(args: Args, config_path: PathBuf) -> (Self, Task<Message>) {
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
            sidebar: sidebar::Sidebar::new(),
            gone: Vec::new(),
            renaming: None,
            rename_text: String::new(),
            tab_query: String::new(),
            scale: 1.0,
            high: WINDOW.height,
            focused: true,
            has_output: false,
            find: None,
            finding: false,
            pending_paste: None,
            sheet: false,
            index: None,
            index_pending: Vec::new(),
            imported: false,
            palette: None,
            finder: None,
            prompt_at: None,
            now: Instant::now(),
            strip: None,
            calm: false,
            entering: Entering::default(),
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
        if !app.args.unattended() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = tx.unbounded_send(Message::Calm(config::reduce_motion()));
            });
        }
        let spawned = app.spawn(tx);
        // The first frame shows everything in place.
        app.settle(false);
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

    /// Whether things move or jump. Scripts take pictures, so theirs jump.
    fn motion(&self) -> bool {
        self.config.window.motion && !self.calm && !self.args.unattended()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.now = Instant::now();
        let (tab, shell) = (self.desk.tab().id, self.desk.focused_id());
        let task = self.handle(message);
        let mut more = Vec::new();
        if self.desk.focused_id() != shell && !self.asking() {
            // What is typed next is for the new shell, not for a box that had the keyboard.
            more.push(self.unfocus());
        }
        if self.desk.tab().id != tab {
            self.list_tab();
            more.push(self.reveal_tab());
        }
        self.settle(self.motion());
        if more.is_empty() {
            return task;
        }
        Task::batch([task].into_iter().chain(more))
    }

    /// Give the keyboard to the text box `id`. The name box does not stay open without it.
    fn focus_box(&mut self, id: &'static str) -> Task<Message> {
        if id != "rename" {
            self.end_rename(true);
        }
        self.finding = id == "find";
        focus(id)
    }

    /// Take the keyboard from whichever text box has it, back to the shell.
    fn unfocus(&mut self) -> Task<Message> {
        self.end_rename(true);
        self.finding = false;
        iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
    }

    /// Send everything that moves to where it belongs now. Nothing else starts a movement, so
    /// the code that opens, closes and reorders things does not know about them.
    fn settle(&mut self, motion: bool) {
        let now = self.now;
        self.settle_sidebar(motion);
        let entering = &mut self.entering;
        for (ease, open) in [
            (&mut entering.find, self.find.is_some()),
            (&mut entering.error, self.error.is_some()),
            (&mut entering.paste, self.pending_paste.is_some()),
            (&mut entering.palette, self.palette.is_some()),
            (&mut entering.sheet, self.sheet),
        ] {
            // Only the way in moves: what is closed must not be in the way.
            let to = f32::from(u8::from(open));
            ease.go(to, motion && open, now);
        }
        if let Some(palette) = &mut self.palette {
            let top = palette::window(palette.shown.len(), palette.selected, self.high).start;
            let row = palette.selected.saturating_sub(top) as f32;
            palette.mark.go(row, motion, now);
        }
        let dim = self.config.window.dim_inactive_panes;
        for (index, tab) in self.desk.tabs.iter().enumerate() {
            for (pane, id) in tab.grid.iter() {
                if let Some(slot) = self.slots.get_mut(id) {
                    let behind = dim && *pane != tab.focus;
                    slot.shade.go(f32::from(u8::from(behind)), motion, now);
                    if index == self.desk.current {
                        slot.mark = None;
                    }
                }
            }
        }
    }

    /// Something is on its way, so the next frame differs from this one.
    fn moving(&self) -> bool {
        let entering = &self.entering;
        let panels = [
            &entering.find,
            &entering.error,
            &entering.paste,
            &entering.palette,
            &entering.sheet,
        ];
        self.sidebar.moving(self.now)
            || panels.iter().any(|ease| ease.moving(self.now))
            || (self.palette.as_ref()).is_some_and(|palette| palette.mark.moving(self.now))
            || (self.slots.values()).any(|slot| slot.left != 0.0 || slot.shade.moving(self.now))
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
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
                    ShellEvent::OutputStart { .. } => {
                        (slot.prompting, slot.running, slot.mark) = (false, true, None);
                    }
                    ShellEvent::CommandFinished { exit_code } => {
                        slot.running = false;
                        let failed = exit_code.is_some_and(|code| code != 0);
                        slot.mark = Some(if failed { Mark::Failed } else { Mark::Done });
                    }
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
            Message::Pane(id, PaneEvent::Bell) => {
                if let Some(slot) = self.slots.get_mut(&id) {
                    slot.mark = Some(Mark::Bell);
                }
            }
            Message::Focus(id) => {
                self.end_rename(true);
                self.focus_id(id);
                self.finding = false;
            }
            Message::SplitResize(event) => {
                self.desk.tab_mut().grid.resize(event.split, event.ratio)
            }
            Message::TabHover(tab) => self.sidebar.hover = Some(tab),
            Message::TabLeave(tab) => {
                if self.sidebar.hover == Some(tab) {
                    self.sidebar.hover = None;
                }
            }
            // A press on a row selects its tab and may start a drag. It ends a rename, as a
            // click away from the box does in Finder.
            Message::TabPress(tab) => {
                self.end_rename(true);
                if let Some(index) = self.desk.position(tab) {
                    self.desk.select(index);
                    self.sidebar.drag = Some(sidebar::Drag::new(tab));
                }
            }
            Message::TabMove(y) => self.drag_tab(y),
            Message::TabDrop => self.drop_tab(),
            Message::CloseTab(tab) => {
                if let Some(index) = self.desk.position(tab) {
                    return self.close_tab(index);
                }
            }
            Message::RenameText(text) => self.rename_text = text,
            Message::RenameSubmit => self.end_rename(true),
            Message::TabQuery(query) => (self.tab_query, self.finding) = (query, false),
            Message::TabGo => {
                if !self.tab_query.trim().is_empty()
                    && let Some(&index) = self.shown_tabs().first()
                {
                    self.desk.select(index);
                }
                self.tab_query.clear();
                return self.unfocus();
            }
            Message::Escape if self.renaming.is_some() => self.end_rename(false),
            Message::Escape => self.tab_query.clear(),
            // macOS leaves the title bar to us, so what one does is done here.
            // shortcut: a double-click always zooms; follow AppleActionOnDoubleClick if someone
            // has set it to minimize.
            Message::Strip => {
                self.end_rename(true);
                let last = self.strip.take();
                if last.is_some_and(|at| self.now - at < DOUBLE_CLICK) {
                    return window::latest().and_then(window::toggle_maximize);
                }
                self.strip = Some(self.now);
                return window::latest().and_then(window::drag);
            }
            Message::Select(select) => return self.select(select),
            Message::Link(cell) => self.open_link(cell),
            Message::Pasted(text) => return self.pasted(text.unwrap_or_default()),
            Message::PasteAnswer(false) => self.pending_paste = None,
            Message::PasteAnswer(true) => {
                // The shell it was meant for may be gone.
                if let Some((id, text)) = self.pending_paste.take()
                    && id == self.desk.focused_id()
                {
                    self.write_paste(text);
                }
            }
            Message::FindQuery(query) => {
                self.finding = true;
                if let Some(find) = &mut self.find {
                    (find.query, find.note) = (query, "");
                }
                self.search(true, true);
            }
            Message::FindStep(forward) => self.search(forward, false),
            Message::FindClose => self.find = None,
            Message::ErrorClose => self.error = None,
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
            Message::PaletteScroll(rows) => {
                if let Some(palette) = &mut self.palette {
                    palette.scroll(rows);
                }
            }
            Message::PaletteFocus => return self.focus_box("palette"),
            Message::PalettePick(index) => {
                if let Some(palette) = &mut self.palette {
                    palette.selected = index;
                }
                return self.confirm_palette(false);
            }
            Message::PaletteGo(split) => return self.confirm_palette(split),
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
                    (find.regex, find.note) = (!find.regex, "");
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
                if let Some(slot) = self.slot_mut() {
                    slot.halt();
                    slot.scroll(lines);
                }
            }
            Message::Glide(lines) => {
                let (motion, now) = (self.motion(), self.now);
                let Some(slot) = self.slot_mut() else {
                    return Task::none();
                };
                match terminal::alternate_scroll(lines as i32, slot.snapshot.mode) {
                    Some(arrows) => self.write(arrows),
                    None => slot.glide(lines, motion, now),
                }
            }
            Message::Tick => {
                let now = self.now;
                for slot in self.slots.values_mut().filter(|slot| slot.left != 0.0) {
                    slot.advance(now);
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
            Message::High(high) => self.high = high,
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
                // A bad config.toml stays on screen. A theme error is replaced by this read.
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
            Message::Calm(calm) => self.calm = calm,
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
        // A command puts away what was waiting for an answer. Two of them toggle such a panel.
        let asked = self.asking();
        self.pending_paste = None;
        if action != Action::Palette {
            self.palette = None;
        }
        if action != Action::Shortcuts {
            self.sheet = false;
        }
        match action {
            // That closed what is in front. The shell behind it stays.
            Action::Close | Action::CloseTab if asked => {}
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
            Action::SelectAll => {
                if let Some(slot) = self.slot_mut() {
                    slot.pane.with_terminal(|terminal| {
                        let term = terminal.term_mut();
                        let (first, last) = (term.topmost_line().0, term.bottommost_line().0);
                        prompts::select_lines(term, first, last);
                    });
                    sync(slot);
                }
            }
            Action::NewTab => self.open_here(None),
            Action::CloseTab => return self.close_tab(self.desk.current),
            Action::ReopenTab => {
                if let Some(gone) = self.gone.pop()
                    && self.open(gone.cwd, gone.ssh, None)
                {
                    self.desk.tab_mut().name = gone.name;
                }
            }
            Action::Close => {
                self.end_rename(true);
                return self.close(self.desk.focused_id());
            }
            Action::Tab(n) => self.desk.select(n.saturating_sub(1) as usize),
            Action::TabPrev => self.desk.cycle(-1),
            Action::TabNext => self.desk.cycle(1),
            Action::TabUp => {
                let at = self.desk.current;
                self.desk.move_tab(at, at.saturating_sub(1));
            }
            Action::TabDown => self.desk.move_tab(self.desk.current, self.desk.current + 1),
            Action::SplitRight => self.open_here(Some(Axis::Vertical)),
            Action::SplitDown => self.open_here(Some(Axis::Horizontal)),
            Action::Focus(direction) => self.desk.focus_neighbor(direction),
            Action::PanePrev => self.desk.cycle_panes(-1),
            Action::PaneNext => self.desk.cycle_panes(1),
            Action::Resize(direction) => self.desk.resize(direction),
            Action::EvenPanes => self.desk.even_panes(),
            Action::ZoomPane => self.desk.zoom(),
            Action::Rename => {
                self.end_rename(true);
                self.sidebar.open = true;
                self.list_tab();
                self.rename_text = self.tab_label(self.desk.current);
                self.renaming = Some(self.desk.focused_id());
                // Selected, so typing replaces the name.
                return self.focus_box("rename").chain(select_all("rename"));
            }
            Action::SearchTabs => {
                self.sidebar.open = true;
                return self.focus_box("tab_search");
            }
            Action::Sidebar => {
                self.sidebar.open = !self.sidebar.open;
                if !self.sidebar.open {
                    // Its boxes must not take keys, or hide tabs, where nobody sees them.
                    self.tab_query.clear();
                    return self.unfocus();
                }
            }
            Action::Find => {
                self.find.get_or_insert_default();
                return self.focus_box("find").chain(select_all("find"));
            }
            Action::FindNext | Action::FindPrev if self.find.is_none() => {
                return self.run(Action::Find);
            }
            Action::FindNext => self.search(true, false),
            Action::FindPrev => self.search(false, false),
            Action::Palette => return self.toggle_palette(),
            Action::PromptPrev => self.jump(true),
            Action::PromptNext => self.jump(false),
            Action::CopyOutput => return self.copy_output(),
            Action::Top => self.glide_to(usize::MAX),
            Action::Bottom => self.glide_to(0),
            Action::Clear => {
                let Some(slot) = self.slot_mut() else {
                    return Task::none();
                };
                let prompting = slot.prompting;
                let own_screen = slot.snapshot.mode.contains(TermMode::ALT_SCREEN);
                if !own_screen {
                    slot.pane.with_terminal(|terminal| {
                        prompts::clear(terminal.term_mut(), prompting);
                    });
                    sync(slot);
                }
                // Ctrl+L has these draw again. Any other program would only echo it.
                if own_screen || prompting {
                    self.write(b"\x0c".to_vec());
                }
            }
            Action::FullScreen => {
                return window::latest().and_then(|id| {
                    window::mode(id).then(move |mode| {
                        window::set_mode(
                            id,
                            match mode {
                                window::Mode::Fullscreen => window::Mode::Windowed,
                                _ => window::Mode::Fullscreen,
                            },
                        )
                    })
                });
            }
            Action::Minimize => return window::latest().and_then(|id| window::minimize(id, true)),
            Action::Shortcuts => self.sheet = !self.sheet,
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
            self.pending_paste = Some((self.desk.focused_id(), text));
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
        let (motion, now) = (self.motion(), self.now);
        let Some(slot) = self.slot_mut() else {
            return;
        };
        let found = slot.pane.with_terminal(|terminal| {
            let term = terminal.term_mut();
            let from = term.grid().display_offset();
            let found = terminal::find(term, &query, regex, forward, from_top)?;
            // The search left the view at the match. Go back, to ease there.
            let to = term.grid().display_offset();
            term.scroll_display(Scroll::Delta(from as i32 - to as i32));
            Ok::<_, ()>(found.then_some(to))
        });
        if let Ok(Some(to)) = found {
            sync(slot);
            slot.glide_to(to, motion, now);
        }
        if let Some(find) = &mut self.find {
            find.note = match found {
                Ok(Some(_)) => "",
                Ok(None) => "No matches",
                Err(()) => "Not a valid regex",
            };
        }
    }

    /// Send input to the program, scrolling back to the bottom first like other terminals do.
    fn write(&mut self, bytes: Vec<u8>) {
        if let Some(slot) = self.slot_mut() {
            slot.halt();
            if slot.snapshot.display_offset != 0 {
                slot.pane
                    .with_terminal(|terminal| terminal.term_mut().scroll_display(Scroll::Bottom));
                sync(slot);
            }
            slot.pane.write(bytes);
        }
    }

    /// Ease the view to `offset` lines back, or as far as the scrollback goes.
    fn glide_to(&mut self, offset: usize) {
        let (motion, now) = (self.motion(), self.now);
        if let Some(slot) = self.slot_mut() {
            slot.glide_to(offset.min(slot.snapshot.history_size), motion, now);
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
        for entry in actions::all().filter(|entry| entry.action != Action::Palette) {
            items.push(Item {
                kind: ItemKind::Action,
                text: entry.label.to_owned(),
            });
        }
        let shown = palette::unfiltered(items.len());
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
            wheel: 0.0,
            mark: Ease::default(),
        });
        self.focus_box("palette")
    }

    fn filter_palette(&mut self) {
        let Some(query) = self.palette.as_ref().map(|palette| palette.query.clone()) else {
            return;
        };
        let shown = if query.is_empty() {
            let len = self.palette.as_ref().map(|palette| palette.items.len());
            palette::unfiltered(len.unwrap_or(0))
        } else if let Some(finder) = &mut self.finder {
            finder.set_pattern(&query);
            finder.matches(50)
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
        // Nothing matches: the query is still there to correct.
        let Some(pick) = pick else {
            return Task::none();
        };
        self.palette = None;
        match pick {
            palette::Pick::Insert(text) => self.write(text.into_bytes()),
            palette::Pick::Run(action) => return self.run(action),
            palette::Pick::Ssh(host) => {
                self.open(None, Some(host), split.then_some(Axis::Vertical));
            }
        }
        Task::none()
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
        let Some(slot) = self.slot() else {
            return;
        };
        let (lines, cursor, history) = slot.pane.with_terminal(|terminal| {
            let prompts = terminal.prompts();
            let lines: Vec<i32> = prompts.into_iter().map(|(line, _)| line).collect();
            let term = terminal.term();
            (
                lines,
                term.grid().cursor.point.line.0,
                term.grid().history_size(),
            )
        });
        let Some(index) = prompts::step(&lines, anchor, cursor, previous) else {
            return;
        };
        self.glide_to(prompts::offset_of(lines[index], history));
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

    /// Drop a search that keeps the current tab out of the list.
    fn list_tab(&mut self) {
        if !self.shown_tabs().contains(&self.desk.current) {
            self.tab_query.clear();
        }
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

    /// What to show on a tab that is not in front: the most pressing of its panes.
    fn tab_mark(&self, index: usize) -> Option<Mark> {
        if index == self.desk.current {
            return None;
        }
        let ids = self.desk.tabs[index].grid.iter().map(|(_, id)| id);
        ids.filter_map(|id| self.slots.get(id))
            .filter_map(|slot| slot.mark.or(slot.running.then_some(Mark::Running)))
            .max()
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

    fn insert_slot(&mut self, id: u64, pane: Pane, cwd: Option<PathBuf>, ssh: Option<String>) {
        self.slots.insert(
            id,
            Slot {
                pane,
                snapshot: Snapshot::default(),
                size: PaneConfig::default().size,
                title: "grammi".into(),
                cwd,
                // The title at once. A later OSC 7 from the server can replace it.
                host: ssh.clone(),
                ssh,
                failed: Vec::new(),
                git: None,
                git_asked: 0,
                prompting: false,
                running: false,
                mark: None,
                shade: Ease::default(),
                up: 0.0,
                left: 0.0,
                glide: Ease::default(),
            },
        );
        self.share_palette();
    }

    fn spawn(&mut self, tx: UnboundedSender<Message>) -> Task<Message> {
        let output = Arc::new(AtomicU64::new(0));
        match self.start_shell(&tx, 1, None, Some(output.clone())) {
            Ok(pane) => self.insert_slot(1, pane, None, None),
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
    fn open_here(&mut self, split: Option<Axis>) {
        let cwd = self.slot().and_then(|slot| slot.cwd.clone());
        self.open(cwd, None, split);
    }

    /// A shell in `cwd`, or ssh to a host, in a new tab or in a split of the focused pane.
    /// Returns whether it started.
    fn open(&mut self, cwd: Option<PathBuf>, ssh: Option<String>, split: Option<Axis>) -> bool {
        let id = self.next_id;
        self.next_id += 1;
        let Some(tx) = self.events() else {
            return false;
        };
        let pane = match &ssh {
            Some(host) => {
                let (program, args) = ("/usr/bin/ssh".into(), vec![host.clone()]);
                self.spawn_pane(&tx, id, program, args, false, None, None)
            }
            None => self.start_shell(&tx, id, cwd.clone(), None),
        };
        match pane {
            Ok(pane) => self.insert_slot(id, pane, cwd, ssh),
            Err(err) => {
                tracing::error!("cannot start a shell: {err}");
                self.error = Some(format!("Cannot start a shell: {err}"));
                return false;
            }
        }
        match split {
            Some(axis) => self.desk.split(axis, id),
            None => self.desk.new_tab(id),
        }
        true
    }

    /// Close the pane of shell `id`. Its `Exited` arrives after the pane is gone and closes nothing.
    fn close(&mut self, id: u64) -> Task<Message> {
        let closed = self.desk.close(id);
        self.closed(closed)
    }

    fn close_tab(&mut self, index: usize) -> Task<Message> {
        // While the tab is still there: it can be reopened with the name.
        self.end_rename(true);
        let closed = self.desk.close_tab(index);
        self.closed(closed)
    }

    /// Drop the shells the desk let go of. Quit after the last tab.
    fn closed(&mut self, closed: Option<layout::Closed>) -> Task<Message> {
        match closed {
            Some(layout::Closed::Pane(id)) => {
                self.slots.remove(&id);
            }
            Some(layout::Closed::Tab(tab)) => {
                let front = tab.grid.get(tab.focus).and_then(|id| self.slots.get(id));
                if let Some(slot) = front {
                    self.gone.push(Gone {
                        name: tab.name,
                        cwd: slot.cwd.clone(),
                        ssh: slot.ssh.clone(),
                    });
                }
                if self.gone.len() > REOPEN {
                    self.gone.remove(0);
                }
                for (_, id) in tab.grid.iter() {
                    self.slots.remove(id);
                }
            }
            Some(layout::Closed::Last) => return iced::exit(),
            None => {}
        }
        Task::none()
    }

    /// The channel `new` created. Stored so later tabs can send on it.
    fn events(&self) -> Option<UnboundedSender<Message>> {
        INBOX_TX.lock().unwrap().clone()
    }

    fn view(&self) -> Element<'_, Message> {
        let paint = Paint::new(&self.look.theme);
        // The sidebar slides under the window's left edge. The terminal has its new width from
        // the first frame of that, so its program is resized once.
        let hidden = sidebar::WIDTH * (1.0 - self.sidebar.slide.get(self.now));
        let right = if self.sidebar.open {
            hidden
        } else {
            hidden - sidebar::WIDTH
        };
        let main = container(self.grid(paint)).padding(Padding {
            top: TITLE_BAR,
            ..Padding::ZERO
        });
        let body = container(row![self.tab_list(paint), main]).padding(Padding {
            left: -hidden,
            right,
            ..Padding::ZERO
        });
        let palette = self.palette.as_ref().map(|palette| {
            let enter = self.entering.palette.get(self.now);
            let window = (self.high, self.scale);
            palette::view(palette, paint, self.look.font, window, enter, self.now)
        });
        let dragging = (self.sidebar.drag.as_ref()).is_some_and(sidebar::Drag::moving);
        // Always the same layers, some of them empty, so each keeps its state: only `from_vec`
        // leaves the empty ones in.
        Stack::from_vec(vec![
            body.into(),
            self.strip(paint),
            self.find_panel(paint).into(),
            self.error_panel(paint).into(),
            self.paste_panel(paint).into(),
            palette.into(),
            self.sheet(paint).into(),
            Watch {
                hear: |event: &Event| self.hear(event),
                pointer: if dragging {
                    mouse::Interaction::Grabbing
                } else {
                    mouse::Interaction::None
                },
            }
            .into(),
        ])
        .width(Fill)
        .height(Fill)
        .into()
    }

    /// A panel that waits for an answer is open. It has the keyboard.
    fn asking(&self) -> bool {
        self.palette.is_some() || self.pending_paste.is_some() || self.sheet
    }

    /// What the window does with an event before the widgets get it, and whether it ends there.
    fn hear(&self, event: &Event) -> (Option<Message>, bool) {
        let (key, place, mods, repeat) = match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                repeat,
                ..
            }) => (key, *physical_key, *modifiers, *repeat),
            Event::Mouse(mouse::Event::CursorMoved { position }) if self.sidebar.drag.is_some() => {
                return (Some(Message::TabMove(position.y)), true);
            }
            Event::Window(window::Event::Resized(size)) => {
                return (Some(Message::High(size.height)), false);
            }
            // Also where no row is under the pointer to see it.
            Event::Mouse(mouse::Event::ButtonReleased(_)) if self.sidebar.drag.is_some() => {
                return (Some(Message::TabDrop), false);
            }
            _ => return (None, false),
        };
        let named = match key {
            Key::Named(named) => Some(*named),
            _ => None,
        };
        let finding = self.finding && self.find.is_some();
        let message = if self.palette.is_some() {
            palette_key(key, mods)
        } else if self.pending_paste.is_some() {
            match named {
                Some(Named::Enter) => Some(Message::PasteAnswer(true)),
                Some(Named::Escape) => Some(Message::PasteAnswer(false)),
                _ => None,
            }
        } else if named == Some(Named::Escape) {
            if self.sheet {
                Some(Message::Action(Action::Shortcuts))
            } else if self.renaming.is_some() {
                Some(Message::Escape)
            } else if finding {
                Some(Message::FindClose)
            } else if !self.tab_query.is_empty() {
                // The search box, if it has the keyboard, lets go of it.
                return (Some(Message::Escape), false);
            } else {
                None
            }
        } else if finding && named == Some(Named::Enter) && mods == keyboard::Modifiers::SHIFT {
            Some(Message::FindStep(false))
        } else {
            None
        };
        if message.is_some() {
            return (message, true);
        }
        match actions::pressed(key, place, mods) {
            Some(action) if action.edits() => (None, false),
            Some(action) if repeat && !action.repeats() => (None, true),
            Some(action) => (Some(Message::Action(action)), true),
            // A text box would type the letter of a chord that does nothing here. Cut is its own.
            None => {
                let letter = matches!(key, Key::Character(_)) && mods.logo();
                (None, letter && key.to_latin(place) != Some('x'))
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            Subscription::run(channel),
            config::watch(self.config_path.clone()).map(|update| match update {
                config::Update::Config(config) => Message::Config(config),
                config::Update::Theme => Message::Theme,
            }),
            iced::system::theme_changes().map(Message::SystemTheme),
        ];
        if !self.asking() {
            subscriptions.push(keyboard::listen().filter_map(edit_key));
        }
        if self.moving() {
            subscriptions.push(window::frames().map(|_| Message::Tick));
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

    fn grid(&self, paint: Paint) -> Element<'_, Message> {
        let focus = self.desk.tab().focus;
        let grid = pane_grid::PaneGrid::new(&self.desk.tab().grid, |pane, id, _maximized| {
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
            pane_grid::Content::new(terminal::View {
                id: *id,
                active,
                shade: slot.shade.get(self.now),
                snapshot: &slot.snapshot,
                up: slot.up,
                size: slot.size,
                padding: self.config.window.padding,
                scale: self.scale,
                focused: self.focused && active,
                keyboard: !self.asking(),
                failed: &slot.failed,
                pill,
                settings: self.settings,
                look: &self.look,
            })
        })
        .spacing(1)
        .on_resize(8, Message::SplitResize);
        // Each pane paints its own background, so this shows between them only.
        container(grid)
            .style(move |_| container::Style {
                background: Some(paint.line.into()),
                ..container::Style::default()
            })
            .into()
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
    if slot.snapshot.display_offset == 0 {
        slot.up = 0.0;
    }
    let offset = slot.snapshot.display_offset as i32;
    // One more: the line below the view shows while it is between two lines.
    let rows = slot.snapshot.rows.len() as i32 + 1;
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

/// Keys the palette handles itself. The others go to its search box.
fn palette_key(key: &Key, mods: keyboard::Modifiers) -> Option<Message> {
    use keyboard::Modifiers;
    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::PaletteClose),
        Key::Named(Named::ArrowUp) if mods.is_empty() => Some(Message::PaletteMove(-1)),
        Key::Named(Named::ArrowDown) if mods.is_empty() => Some(Message::PaletteMove(1)),
        Key::Character("p") if mods == Modifiers::CTRL => Some(Message::PaletteMove(-1)),
        Key::Character("n") if mods == Modifiers::CTRL => Some(Message::PaletteMove(1)),
        Key::Named(Named::Enter) if (mods - Modifiers::SHIFT).is_empty() => {
            Some(Message::PaletteGo(mods.shift()))
        }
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

/// Copy, paste and select all in the terminal, for a key press that no text box took.
fn edit_key(event: keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    let action = actions::pressed(&key, physical_key, modifiers)?;
    action.edits().then_some(Message::Action(action))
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
    fn a_view_moves_by_parts_of_a_line_and_stops_at_both_ends() {
        // From the bottom, a bit up: the line above shows, and output keeps the view there.
        let (offset, up) = travel(0, 0.0, 0.25, 100);
        assert_eq!((offset, up), (1, 0.75));
        assert_eq!(travel(offset, up, 0.75, 100), (1, 0.0));
        assert_eq!(travel(offset, up, 1.5, 100), (2, 0.25));
        assert_eq!(travel(offset, up, -0.25, 100), (0, 0.0));
        assert_eq!(travel(10, 0.5, 0.0, 100), (10, 0.5));
        assert_eq!(travel(10, 0.5, -3.0, 100), (7, 0.5));
        // Never past the ends.
        assert_eq!(travel(2, 0.0, -50.0, 100), (0, 0.0));
        assert_eq!(travel(99, 0.5, 0.75, 100), (100, 0.75));
        assert_eq!(travel(99, 0.5, 4.0, 100), (100, 0.0));
        assert_eq!(travel(0, 0.0, 3.0, 0), (0, 0.0));
        assert_eq!(travel(5, 0.0, f32::MAX, 100), (100, 0.0));
        assert_eq!(travel(5, 0.0, f32::MIN, 100), (0, 0.0));
    }

    #[test]
    fn the_palette_takes_only_the_keys_it_needs() {
        use keyboard::Modifiers;
        let named = |key, mods| palette_key(&Key::Named(key), mods);
        let typed = |key: &str, mods| palette_key(&Key::Character(key.into()), mods);
        let none = Modifiers::empty();
        assert!(matches!(
            named(Named::Escape, none),
            Some(Message::PaletteClose)
        ));
        assert!(matches!(
            named(Named::ArrowDown, none),
            Some(Message::PaletteMove(1))
        ));
        assert!(matches!(
            named(Named::Enter, none),
            Some(Message::PaletteGo(false))
        ));
        assert!(matches!(
            named(Named::Enter, Modifiers::SHIFT),
            Some(Message::PaletteGo(true))
        ));
        assert!(matches!(
            typed("n", Modifiers::CTRL),
            Some(Message::PaletteMove(1))
        ));
        // The search box edits with these, and commands stay commands.
        assert!(typed("n", none).is_none());
        assert!(named(Named::ArrowUp, Modifiers::LOGO).is_none());
        assert!(named(Named::ArrowLeft, none).is_none());
    }

    #[test]
    fn tab_search_ignores_case_and_finds_the_branch() {
        assert!(tab_matches("", &["zsh", ""]));
        assert!(tab_matches(" GRAM ", &["grammi", ""]));
        assert!(tab_matches("feat", &["zsh", "feature/x"]));
        assert!(!tab_matches("vim", &["zsh", "main"]));
    }
}
