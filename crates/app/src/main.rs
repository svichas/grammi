//! `myterm`: the iced app (window, tabs, splits, rendering, input, config).
//!
//! Debug flags: `--bench-startup` exits once the first frame with shell output
//! is drawn; `--screenshot <path> [--script <file>]` types the script, waits for
//! the output to settle, saves a PNG of the window and exits; `--focused` draws as
//! if the window had keyboard focus, without taking it; `--bench-latency` reports
//! keypress-to-frame latency (see `bench`).

mod bench;
mod config;
mod script;
mod terminal;
mod theme;

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use iced::futures::{Stream, StreamExt, stream};
use iced::keyboard::key::Named;
use iced::theme::Mode;
use iced::widget::{column, container, text};
use iced::{Element, Fill, Padding, Size, Subscription, Task, keyboard, window};
use myterm_core::alacritty_terminal::grid::Scroll;
use myterm_core::alacritty_terminal::term::TermMode;
use myterm_core::alacritty_terminal::vte::ansi::{
    Color as AnsiColor, CursorShape, CursorStyle, NamedColor,
};
use myterm_core::{EventSink, Pane, PaneConfig, PaneEvent, PaneSize, Snapshot};
use tracing_subscriber::EnvFilter;

use config::Config;
use terminal::Look;
use theme::Theme;

/// Room at the top for the traffic lights of the merged title bar, above the padding.
const TITLE_BAR: f32 = 28.0;
/// Font zoom limits, in points.
const FONT_SIZES: (f32, f32) = (6.0, 72.0);
/// Half a blink period.
const BLINK: Duration = Duration::from_millis(530);
/// The bundled JetBrains Mono (OFL, `assets/fonts`), the default font.
const FONTS: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

fn main() -> iced::Result {
    let filter = EnvFilter::try_from_env("MYTERM_LOG").unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    let args = parse_args(std::env::args().skip(1)).unwrap_or_else(|err| {
        eprintln!("myterm: {err}");
        std::process::exit(2);
    });

    let app = iced::application(move || App::new(args.clone()), App::update, App::view);
    FONTS
        .into_iter()
        .fold(app, |app, font| app.font(font))
        .title(App::title)
        .subscription(App::subscription)
        .style(App::style)
        .window(window::Settings {
            size: Size::new(900.0, 600.0),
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
}

/// App commands bound to keys (BRIEF §6); the script and, from M5, the palette run them by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    OpenConfig,
}

impl Action {
    pub fn from_name(name: &str) -> Option<Action> {
        Some(match name {
            "zoom_in" => Action::ZoomIn,
            "zoom_out" => Action::ZoomOut,
            "zoom_reset" => Action::ZoomReset,
            "open_config" => Action::OpenConfig,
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
    pane: Option<Pane>,
    snapshot: Snapshot,
    size: PaneSize,
    scale: f32,
    title: String,
    /// The window has keyboard focus.
    focused: bool,
    /// For the benchmarks: the shell's first output reached the snapshot.
    has_output: bool,
    /// `--bench-latency` state.
    latency: Option<bench::Latency>,
}

enum Message {
    Pane(PaneEvent),
    /// Bytes for the program; the view first scrolls back to the bottom.
    Input(Vec<u8>),
    /// A named key from `--script`.
    Key(Named),
    /// The wheel outside mouse reporting, in lines up (negative: down): arrow keys on the
    /// alternate screen, else the view moves through the scrollback.
    Scroll(i32),
    Resize(PaneSize),
    Scale(f32),
    /// The window gained (`true`) or lost keyboard focus.
    Focused(bool),
    Action(Action),
    /// Half a cursor blink period passed.
    Blink,
    /// The config file was saved.
    Config(Result<Config, String>),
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
            pane: None,
            snapshot: Snapshot::default(),
            size: PaneConfig::default().size,
            scale: 1.0,
            title: "myterm".into(),
            focused: true,
            has_output: false,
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
        if let Some(pane) = &self.pane {
            let (lines, cursor) = (
                self.config.terminal.scrollback_lines,
                cursor_style(&self.config.cursor),
            );
            pane.with_terminal(|terminal| terminal.set_options(lines, cursor));
            pane.update_snapshot(&mut self.snapshot);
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
        if let Some(pane) = &self.pane {
            let colors = self.look.theme.colors();
            pane.with_terminal(|terminal| terminal.set_palette(colors));
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Pane(PaneEvent::Wakeup) => {
                let Some(pane) = &self.pane else {
                    return Task::none();
                };
                pane.update_snapshot(&mut self.snapshot);
                if let Some(latency) = &mut self.latency {
                    latency.output(self.snapshot.cursor.map(|cursor| cursor.col));
                }
                if !self.has_output {
                    // shortcut: first output, not first prompt; switch to OSC 133 in M5
                    self.has_output = self.snapshot.rows.iter().flatten().any(|c| c.c != ' ');
                }
            }
            Message::Pane(PaneEvent::Title(title)) => {
                self.title = title.unwrap_or_else(|| "myterm".into());
            }
            Message::Pane(PaneEvent::Exited(_)) => return iced::exit(),
            // Bell, OSC 52 and shell-integration markers come in later milestones.
            Message::Pane(_) => {}
            Message::Input(bytes) => {
                self.look.cursor_on = true;
                self.write(bytes);
            }
            Message::Key(key) => {
                if let Some(bytes) = terminal::encode_named(key, self.snapshot.mode) {
                    self.write(bytes);
                }
            }
            Message::Scroll(lines) => match terminal::alternate_scroll(lines, self.snapshot.mode) {
                Some(arrows) => self.write(arrows),
                None => self.scroll(Scroll::Delta(lines)),
            },
            Message::Resize(size) => {
                self.size = size;
                if let Some(pane) = &self.pane {
                    pane.resize(size);
                    pane.update_snapshot(&mut self.snapshot);
                }
            }
            Message::Scale(scale) => self.scale = scale,
            Message::Focused(_) if self.args.focused => {}
            Message::Focused(focused) => {
                self.focused = focused;
                self.look.cursor_on = true;
                if let Some(pane) = &self.pane
                    && self.snapshot.mode.contains(TermMode::FOCUS_IN_OUT)
                {
                    pane.write(if focused { &b"\x1b[I"[..] } else { b"\x1b[O" });
                }
            }
            Message::Action(action) => self.run(action),
            Message::Blink => self.look.cursor_on = !self.look.cursor_on,
            Message::Config(Ok(config)) => self.apply(config),
            Message::Config(Err(err)) => {
                tracing::warn!("{err}");
                self.error = Some(err);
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
                let col = self.snapshot.cursor.map(|cursor| cursor.col);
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

    fn run(&mut self, action: Action) {
        let size = self.config.font.size;
        match action {
            Action::ZoomIn => self.look.font_size = (self.look.font_size + 1.0).min(FONT_SIZES.1),
            Action::ZoomOut => self.look.font_size = (self.look.font_size - 1.0).max(FONT_SIZES.0),
            Action::ZoomReset => self.look.font_size = size.clamp(FONT_SIZES.0, FONT_SIZES.1),
            Action::OpenConfig => {
                if let Err(err) = config::open(&self.config_path) {
                    tracing::error!("cannot open {}: {err}", self.config_path.display());
                }
            }
        }
    }

    /// Send input to the program, scrolling back to the bottom first like other terminals do.
    fn write(&mut self, bytes: Vec<u8>) {
        if self.snapshot.display_offset != 0 {
            self.scroll(Scroll::Bottom);
        }
        if let Some(pane) = &self.pane {
            pane.write(bytes);
        }
    }

    /// Move the view through the scrollback.
    fn scroll(&mut self, scroll: Scroll) {
        if let Some(pane) = &self.pane {
            pane.with_terminal(|terminal| terminal.term_mut().scroll_display(scroll));
            pane.update_snapshot(&mut self.snapshot);
        }
    }

    fn spawn(&mut self, tx: UnboundedSender<Message>) -> Task<Message> {
        let output = Arc::new(AtomicU64::new(0));
        let sink: EventSink = {
            let (tx, output) = (tx.clone(), output.clone());
            Arc::new(move |event| {
                output.fetch_add(1, Ordering::Relaxed);
                // Unbounded, so core's reader thread never waits on the UI.
                let _ = tx.unbounded_send(Message::Pane(event));
            })
        };
        match Pane::spawn(
            PaneConfig {
                program: self.config.shell.program.clone(),
                size: self.size,
                scrollback_lines: self.config.terminal.scrollback_lines,
                cursor: cursor_style(&self.config.cursor),
                shell_integration: self.config.shell.integration,
                ..PaneConfig::default()
            },
            sink,
        ) {
            Ok(pane) => {
                self.pane = Some(pane);
                self.share_palette();
            }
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

    fn view(&self) -> Element<'_, Message> {
        let padding = self.config.window.padding;
        let terminal = container(terminal::View::new(
            &self.snapshot,
            self.size,
            self.scale,
            self.focused,
            self.settings,
            &self.look,
        ))
        .padding(Padding {
            top: TITLE_BAR + padding,
            ..Padding::new(padding)
        })
        .height(Fill);
        let Some(error) = &self.error else {
            return terminal.into();
        };
        // shortcut: plain red bar; style it with the theme's UI colors when tabs land (M4).
        let theme = &self.look.theme;
        let (bar, ink) = (theme.ansi[1], theme.background);
        let bar = container(text(error).font(self.look.font).size(12))
            .padding([4.0, padding])
            .width(Fill)
            .style(move |_| container::Style {
                background: Some(rgb(bar).into()),
                text_color: Some(rgb(ink)),
                ..container::Style::default()
            });
        column![terminal, bar].into()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            Subscription::run(channel),
            keyboard::listen().filter_map(shortcut),
            config::watch(self.config_path.clone()).map(Message::Config),
            iced::system::theme_changes().map(Message::SystemTheme),
        ];
        if self.focused && self.snapshot.cursor.is_some_and(|cursor| cursor.blinking) {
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
        self.title.clone()
    }

    fn style(&self, _theme: &iced::Theme) -> iced::theme::Style {
        let named = |name| {
            terminal::color(
                AnsiColor::Named(name),
                &self.snapshot.colors,
                &self.look.theme,
            )
        };
        iced::theme::Style {
            background_color: named(NamedColor::Background),
            text_color: named(NamedColor::Foreground),
        }
    }
}

fn settings(config: &Config) -> Settings {
    Settings {
        option_as_meta: config.terminal.option_as_meta,
    }
}

/// The font `config` asks for, `zoom` points larger; the theme is picked by `select_theme`.
fn look(config: &Config, zoom: f32) -> Look {
    // shortcut: leaks the family name (a few bytes) per config load; intern it if reloads get frequent.
    let family: &'static str = Box::leak(config.font.family.clone().into_boxed_str());
    Look {
        font: terminal::font(family),
        font_size: (config.font.size + zoom).clamp(FONT_SIZES.0, FONT_SIZES.1),
        line_height: config.font.line_height,
        theme: Theme::default(),
        cursor_on: true,
    }
}

fn rgb(c: myterm_core::alacritty_terminal::vte::ansi::Rgb) -> iced::Color {
    iced::Color::from_rgb8(c.r, c.g, c.b)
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

/// The action for a key press the terminal left alone: the Cmd shortcuts.
// shortcut: fixed bindings; make them configurable with the palette's actions in M5.
fn shortcut(event: keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    let keyboard::Key::Character(c) = key.as_ref() else {
        return None;
    };
    let action = match c {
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
    }
}
