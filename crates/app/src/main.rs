//! `myterm`: the iced app (window, tabs, splits, rendering, input, config).
//!
//! Debug flags: `--bench-startup` exits once the first frame with shell output
//! is drawn; `--screenshot <path> [--script <file>]` types the script, waits for
//! the output to settle, saves a PNG of the window and exits.

mod script;
mod terminal;

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use iced::futures::channel::mpsc::{self, UnboundedSender};
use iced::futures::{Stream, StreamExt, stream};
use iced::keyboard::key::Named;
use iced::widget::container;
use iced::{Element, Padding, Size, Subscription, Task, window};
use myterm_core::alacritty_terminal::grid::Scroll;
use myterm_core::alacritty_terminal::term::TermMode;
use myterm_core::alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor};
use myterm_core::{EventSink, Pane, PaneConfig, PaneEvent, PaneSize, Snapshot};
use tracing_subscriber::EnvFilter;

/// Window padding (BRIEF §5), plus room at the top for the traffic lights of the merged title bar.
const PADDING: f32 = 12.0;
const TITLE_BAR: f32 = 28.0;

fn main() -> iced::Result {
    let filter = EnvFilter::try_from_env("MYTERM_LOG").unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    let args = parse_args(std::env::args().skip(1)).unwrap_or_else(|err| {
        eprintln!("myterm: {err}");
        std::process::exit(2);
    });

    iced::application(move || App::new(args.clone()), App::update, App::view)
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
    screenshot: Option<PathBuf>,
    script: Vec<script::Step>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bench-startup" => parsed.bench_startup = true,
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

/// Settings the terminal's input follows. M2 loads them from config.toml.
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    /// `terminal.option_as_meta`.
    option_as_meta: OptionAsMeta,
}

/// Which Option keys act as Meta (Esc + key) instead of typing macOS's Option characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)] // only the default until M2 reads config.toml
enum OptionAsMeta {
    None,
    #[default]
    Left,
    Right,
    Both,
}

struct App {
    args: Args,
    settings: Settings,
    pane: Option<Pane>,
    snapshot: Snapshot,
    size: PaneSize,
    scale: f32,
    title: String,
    /// The window has keyboard focus.
    focused: bool,
    /// `--bench-startup`: shell output reached the snapshot, so the next frame ends the run.
    has_output: bool,
}

enum Message {
    /// The channel into the app is open: spawn the shell with this sender.
    Ready(UnboundedSender<Message>),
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
    /// `--script` typed everything and the output settled.
    ScriptDone,
    Frame,
}

impl App {
    fn new(args: Args) -> (Self, Task<Message>) {
        let app = App {
            args,
            settings: Settings::default(),
            pane: None,
            snapshot: Snapshot::default(),
            size: PaneConfig::default().size,
            scale: 1.0,
            title: "myterm".into(),
            focused: true,
            has_output: false,
        };
        (
            app,
            window::latest()
                .and_then(window::scale_factor)
                .map(Message::Scale),
        )
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Ready(tx) => return self.spawn(tx),
            Message::Pane(PaneEvent::Wakeup) => {
                let Some(pane) = &self.pane else {
                    return Task::none();
                };
                pane.update_snapshot(&mut self.snapshot);
                if self.args.bench_startup && !self.has_output {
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
            Message::Input(bytes) => self.write(bytes),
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
            Message::Focused(focused) => {
                self.focused = focused;
                if let Some(pane) = &self.pane
                    && self.snapshot.mode.contains(TermMode::FOCUS_IN_OUT)
                {
                    pane.write(if focused { &b"\x1b[I"[..] } else { b"\x1b[O" });
                }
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
            Message::Frame => return iced::exit(),
        }
        Task::none()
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
                size: self.size,
                ..PaneConfig::default()
            },
            sink,
        ) {
            Ok(pane) => self.pane = Some(pane),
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
        container(terminal::View::new(
            &self.snapshot,
            self.size,
            self.scale,
            self.focused,
            self.settings,
        ))
        .padding(Padding {
            top: TITLE_BAR + PADDING,
            ..Padding::new(PADDING)
        })
        .into()
    }

    fn subscription(&self) -> Subscription<Message> {
        let events = Subscription::run(channel);
        if self.has_output {
            return Subscription::batch([events, window::frames().map(|_| Message::Frame)]);
        }
        events
    }

    fn title(&self) -> String {
        self.title.clone()
    }

    fn style(&self, _theme: &iced::Theme) -> iced::theme::Style {
        let named = |name| terminal::color(AnsiColor::Named(name), &self.snapshot.colors);
        iced::theme::Style {
            background_color: named(NamedColor::Background),
            text_color: named(NamedColor::Foreground),
        }
    }
}

/// A channel into the app. Its first message carries the sender; the pane's
/// event sink and the script runner send through it. No polling: idle means asleep.
fn channel() -> impl Stream<Item = Message> {
    let (tx, rx) = mpsc::unbounded();
    stream::iter([Message::Ready(tx)]).chain(rx)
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
