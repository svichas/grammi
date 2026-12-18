//! `myterm-core`: PTY spawn, reader loop, OSC scanner and terminal-state wrapper.
//!
//! No UI dependencies and no async runtime: plain threads plus channels.
//!
//! - [`Terminal`] is the terminal state without a PTY: it parses bytes and produces
//!   [`Snapshot`]s. Tests and benchmarks use it directly.
//! - [`Pane`] owns a PTY running the shell, a reader thread that feeds a shared
//!   [`Terminal`], and a writer thread for input. It reports [`PaneEvent`]s to an
//!   [`EventSink`].
//!
//! This file is the cross-crate contract. Changing a public item here needs a
//! `docs/DECISIONS.md` entry.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

pub use alacritty_terminal;
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::CursorShape;

/// The `alacritty_terminal` state behind a [`Terminal`]. Use it for selection,
/// scrolling the viewport and search; never hold it longer than needed.
pub type Term = alacritty_terminal::Term<EventProxy>;

/// Receives `alacritty_terminal` events for one [`Terminal`]. Opaque.
pub struct EventProxy {
    _private: (),
}

impl alacritty_terminal::event::EventListener for EventProxy {
    fn send_event(&self, _event: alacritty_terminal::event::Event) {
        todo!()
    }
}

/// Size of a pane in cells, plus one cell's size in physical pixels.
///
/// The pixel size is only reported to the program (`TIOCSWINSZ`, `CSI 14 t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

/// What a [`Pane`] runs and how.
#[derive(Clone, Debug)]
pub struct PaneConfig {
    /// Shell to run. Default `/bin/zsh`.
    pub program: PathBuf,
    /// Arguments. Default `["-l"]` (login shell).
    pub args: Vec<String>,
    /// Working directory. `None` means `$HOME`.
    pub cwd: Option<PathBuf>,
    /// Extra environment. Core always sets `TERM=xterm-256color`,
    /// `COLORTERM=truecolor`, `TERM_PROGRAM=myterm` and a UTF-8 `LANG` if unset.
    pub env: Vec<(String, String)>,
    pub size: PaneSize,
    /// Scrollback cap in lines. Default 10,000.
    pub scrollback_lines: usize,
    /// Inject the zsh shell-integration shims through `ZDOTDIR` (see `shell/zsh`).
    pub shell_integration: bool,
}

impl Default for PaneConfig {
    fn default() -> Self {
        Self {
            program: PathBuf::from("/bin/zsh"),
            args: vec!["-l".into()],
            cwd: None,
            env: Vec::new(),
            size: PaneSize {
                cols: 80,
                rows: 24,
                cell_width: 8,
                cell_height: 16,
            },
            scrollback_lines: 10_000,
            shell_integration: true,
        }
    }
}

/// Something a pane reports to the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneEvent {
    /// New content to draw. Coalesced: after one `Wakeup`, the next is only sent
    /// once [`Pane::update_snapshot`] has run.
    Wakeup,
    /// Title set by OSC 0/2. `None` resets it.
    Title(Option<String>),
    /// BEL.
    Bell,
    /// OSC 52 request to put text on the clipboard.
    ClipboardStore(String),
    /// Shell-integration marker (OSC 133 / OSC 7).
    Shell(ShellEvent),
    /// The child exited, with its exit code when known. Nothing follows it.
    Exited(Option<i32>),
}

/// Shell-integration markers scanned from the PTY byte stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// OSC 133;A: a prompt is about to be drawn.
    PromptStart,
    /// OSC 133;B: the prompt ended; the user is typing a command.
    CommandStart,
    /// OSC 133;C: the command started. `command` is its text when the hook sent it.
    OutputStart { command: Option<String> },
    /// OSC 133;D: the command finished.
    CommandFinished { exit_code: Option<i32> },
    /// OSC 7: current working directory, with the host it is on.
    Cwd { host: Option<String>, path: PathBuf },
}

/// Called on a pane's reader thread for every [`PaneEvent`]. Must not block.
pub type EventSink = Arc<dyn Fn(PaneEvent) + Send + Sync>;

/// Copy of the visible screen, owned by the UI and updated in place.
///
/// Rows are viewport rows: row 0 is the top of what is on screen, whatever the
/// scroll position. Grid points (selection) use `alacritty_terminal` lines, so
/// viewport row `r` is grid line `r - display_offset`.
#[derive(Clone)]
pub struct Snapshot {
    /// Visible rows, top to bottom; each has exactly `cols` cells.
    pub rows: Vec<Vec<Cell>>,
    pub cols: usize,
    /// Rows changed by the last update: every row after a full damage.
    pub damaged_rows: Vec<usize>,
    /// The cursor, or `None` when hidden or scrolled out of view.
    pub cursor: Option<SnapshotCursor>,
    pub mode: TermMode,
    /// Lines the view is scrolled back into history; 0 is the bottom.
    pub display_offset: usize,
    /// Lines of scrollback stored.
    pub history_size: usize,
    pub selection: Option<SelectionRange>,
    /// Colors the program set with OSC 4/10/11/12; they override the theme.
    pub colors: Colors,
}

impl Default for Snapshot {
    fn default() -> Self {
        todo!()
    }
}

/// Where and how to draw the cursor, in viewport coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotCursor {
    pub row: usize,
    pub col: usize,
    pub shape: CursorShape,
}

/// Terminal state without a PTY: the parser plus `alacritty_terminal`'s grid,
/// with our OSC 133 / OSC 7 scanning on top.
pub struct Terminal {
    _private: (),
}

impl Terminal {
    pub fn new(_size: PaneSize, _scrollback_lines: usize) -> Self {
        todo!()
    }

    /// Parse program output.
    pub fn feed(&mut self, _bytes: &[u8]) {
        todo!()
    }

    /// Take the events produced since the last call, in order. Never yields
    /// [`PaneEvent::Wakeup`] or [`PaneEvent::Exited`]; those come from [`Pane`].
    pub fn drain_events(&mut self) -> Vec<PaneEvent> {
        todo!()
    }

    /// Take the bytes the program expects back (DA, DSR, color queries).
    pub fn drain_replies(&mut self) -> Vec<u8> {
        todo!()
    }

    pub fn resize(&mut self, _size: PaneSize) {
        todo!()
    }

    /// Copy what changed since the last call into `snapshot`, then reset damage.
    pub fn update_snapshot(&mut self, _snapshot: &mut Snapshot) {
        todo!()
    }

    /// Default colors (from the theme) used to answer OSC 4/10/11 queries.
    pub fn set_palette(&mut self, _colors: Colors) {
        todo!()
    }

    pub fn term(&self) -> &Term {
        todo!()
    }

    pub fn term_mut(&mut self) -> &mut Term {
        todo!()
    }

    /// The visible screen as text, one line per row, trailing spaces trimmed.
    /// For golden tests.
    pub fn screen_text(&self) -> String {
        todo!()
    }
}

/// A shell running in a PTY.
///
/// Spawning starts two threads: a reader that reads the PTY in 64 KB chunks
/// and feeds the shared [`Terminal`], and a writer that sends input and replies
/// to the PTY. Dropping the pane hangs up the child and stops both threads.
pub struct Pane {
    _private: (),
}

impl Pane {
    /// Start `config.program` in a new PTY. Events go to `sink`.
    pub fn spawn(_config: PaneConfig, _sink: EventSink) -> std::io::Result<Pane> {
        todo!()
    }

    /// Send input (keys, paste) to the program. Never blocks.
    pub fn write(&self, _bytes: impl Into<Cow<'static, [u8]>>) {
        todo!()
    }

    /// Resize the grid (with reflow) and the PTY.
    pub fn resize(&self, _size: PaneSize) {
        todo!()
    }

    /// Lock, copy the damaged visible rows into `snapshot`, unlock. Also re-arms
    /// [`PaneEvent::Wakeup`].
    pub fn update_snapshot(&self, _snapshot: &mut Snapshot) {
        todo!()
    }

    /// Run `f` with the terminal locked. Keep `f` short: the reader waits on it.
    pub fn with_terminal<R>(&self, _f: impl FnOnce(&mut Terminal) -> R) -> R {
        todo!()
    }

    /// Process id of the child.
    pub fn pid(&self) -> u32 {
        todo!()
    }
}
