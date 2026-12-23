//! `grammi-core`: PTY spawn, reader loop, OSC scanner and terminal-state wrapper.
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
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

pub use alacritty_terminal;
use alacritty_terminal::event::{Event, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Cell, Flags, Hyperlink};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{ClipboardType, Config, TermDamage, TermMode, point_to_viewport};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor, Rgb};
use crossbeam_channel::{Receiver, Sender};

mod osc;
mod pty;
mod shims;

/// Hyperlink on column 0 of a prompt line. Not a URL, so Cmd+click ignores it.
pub const PROMPT_URI: &str = "grammi://prompt";
/// Same cell, after the command exits non-zero.
pub const FAILED_URI: &str = "grammi://fail";

/// The `alacritty_terminal` state behind a [`Terminal`]. Use it for selection,
/// scrolling the viewport and search; never hold it longer than needed.
pub type Term = alacritty_terminal::Term<EventProxy>;

/// Receives `alacritty_terminal` events for one [`Terminal`]. Opaque.
pub struct EventProxy {
    events: Sender<PaneEvent>,
    replies: Sender<Event>,
}

impl alacritty_terminal::event::EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let event = match event {
            Event::Title(title) => PaneEvent::Title(Some(title)),
            Event::ResetTitle => PaneEvent::Title(None),
            Event::Bell => PaneEvent::Bell,
            // macOS has no primary selection: OSC 52 `p`/`s` are dropped, as in Alacritty.
            Event::ClipboardStore(ClipboardType::Clipboard, text) => {
                PaneEvent::ClipboardStore(text)
            }
            Event::PtyWrite(_) | Event::ColorRequest(..) | Event::TextAreaSizeRequest(_) => {
                let _ = self.replies.send(event);
                return;
            }
            // ClipboardLoad stays off (no OSC 52 paste); the rest is state the UI reads itself.
            _ => return,
        };
        let _ = self.events.send(event);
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
    /// `COLORTERM=truecolor`, `TERM_PROGRAM=grammi` and a UTF-8 `LANG` if unset.
    pub env: Vec<(String, String)>,
    pub size: PaneSize,
    /// Scrollback cap in lines. Default 10,000.
    pub scrollback_lines: usize,
    /// Cursor style until the program sets one (DECSCUSR). Default: steady block.
    pub cursor: CursorStyle,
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
            cursor: CursorStyle::default(),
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
///
/// Events can still arrive after the [`Pane`] is dropped (a last `Exited`, maybe a
/// `Wakeup`); ignore events for panes you have removed.
pub type EventSink = Arc<dyn Fn(PaneEvent) + Send + Sync>;

/// Copy of the visible screen, owned by the UI and updated in place.
///
/// Rows are viewport rows: row 0 is the top of what is on screen, whatever the
/// scroll position. Grid points (selection) use `alacritty_terminal` lines, so
/// viewport row `r` is grid line `r - display_offset`.
#[derive(Clone, Default)]
pub struct Snapshot {
    /// Visible rows, top to bottom; each has exactly `cols` cells.
    pub rows: Vec<Vec<Cell>>,
    /// The line just below the view, to draw it part way through a scroll. Empty when the
    /// view is not scrolled back.
    pub below: Vec<Cell>,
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

/// Where and how to draw the cursor, in viewport coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotCursor {
    /// `rows.len()` when it is on [`Snapshot::below`].
    pub row: usize,
    pub col: usize,
    pub shape: CursorShape,
    /// The program or the default style asks for a blinking cursor.
    pub blinking: bool,
}

/// Terminal state without a PTY: the parser plus `alacritty_terminal`'s grid,
/// with our OSC 133 / OSC 7 scanning on top.
pub struct Terminal {
    term: Term,
    parser: Processor,
    events: Receiver<PaneEvent>,
    replies: Receiver<Event>,
    size: PaneSize,
    palette: Colors,
    scrollback_lines: usize,
    /// OSC 7 and OSC 133 scanner.
    shell: osc::Scan,
    shell_events: Vec<PaneEvent>,
}

impl Terminal {
    pub fn new(size: PaneSize, scrollback_lines: usize) -> Self {
        let size = clamp(size);
        let (events_tx, events) = crossbeam_channel::unbounded();
        let (replies_tx, replies) = crossbeam_channel::unbounded();
        let config = Config {
            scrolling_history: scrollback_lines,
            ..Default::default()
        };
        let dims = TermSize::new(size.cols.into(), size.rows.into());
        let proxy = EventProxy {
            events: events_tx,
            replies: replies_tx,
        };
        Self {
            term: Term::new(config, &dims, proxy),
            parser: Processor::new(),
            events,
            replies,
            size,
            palette: Colors::default(),
            scrollback_lines,
            shell: osc::Scan::default(),
            shell_events: Vec::new(),
        }
    }

    /// Parse program output.
    pub fn feed(&mut self, bytes: &[u8]) {
        let grid = self.term.grid();
        let (offset, history) = (grid.display_offset(), grid.history_size());
        // shortcut: a synchronized update (mode 2026) that never ends shows with the next output
        // after its 150 ms timeout, not at it; poll the PTY with that deadline if that ever shows.
        let sync_end = self.parser.sync_timeout().sync_timeout();
        if sync_end.is_some_and(|end| end <= Instant::now()) {
            self.parser.stop_sync(&mut self.term);
        }
        // Feed up to each OSC so the cursor is still on that line when we mark it.
        let mut start = 0;
        for (end, event) in self.shell.push(bytes) {
            self.parser.advance(&mut self.term, &bytes[start..end]);
            self.note(event);
            start = end;
        }
        if start < bytes.len() {
            self.parser.advance(&mut self.term, &bytes[start..]);
        }
        if offset != 0 {
            self.keep_scrolled_view(offset, history);
        }
    }

    /// alacritty_terminal 0.26 moves a scrolled-back view on every scroll of a region that
    /// starts below the top, though nothing enters the history, and indexes out of bounds
    /// once the view passes the history. Keep the view on the same lines instead.
    fn keep_scrolled_view(&mut self, offset: usize, history: usize) {
        let grid = self.term.grid();
        let (now, lines) = (grid.display_offset() as i32, grid.history_size());
        // shortcut: once the history is full, real scrolls also move the offset without growing
        // it, so only the bounds are kept; fix upstream (move the offset only for top regions).
        let kept = if history < self.scrollback_lines {
            offset + lines.saturating_sub(history)
        } else {
            now as usize
        };
        let delta = kept.min(lines) as i32 - now;
        if delta != 0 {
            self.term.scroll_display(Scroll::Delta(delta));
        }
    }

    fn note(&mut self, event: ShellEvent) {
        match &event {
            // B and C land after the prompt is drawn, so column 0 is the prompt.
            ShellEvent::CommandStart | ShellEvent::OutputStart { .. } => self.mark_prompt(),
            ShellEvent::CommandFinished {
                exit_code: Some(code),
            } if *code != 0 => {
                self.fail_last_prompt();
            }
            _ => {}
        }
        self.shell_events.push(PaneEvent::Shell(event));
    }

    /// Remember this line as a prompt. A cell that already has a link (a prompt
    /// mark, a failure, or a real URL) is left as it is.
    fn mark_prompt(&mut self) {
        let line = self.term.grid().cursor.point.line;
        let cell = &mut self.term.grid_mut()[line][Column(0)];
        if cell.hyperlink().is_some() {
            return;
        }
        cell.set_hyperlink(Some(Hyperlink::new(Some("grammi"), PROMPT_URI.to_owned())));
    }

    fn fail_last_prompt(&mut self) {
        let found = {
            let grid = self.term.grid();
            let cursor = grid.cursor.point.line.0;
            let start = -(grid.history_size() as i32);
            (start..=cursor).rev().find(|&line| {
                grid[Line(line)][Column(0)]
                    .hyperlink()
                    .is_some_and(|link| link.uri() == PROMPT_URI || link.uri() == FAILED_URI)
            })
        };
        let Some(line) = found else {
            return;
        };
        self.term.grid_mut()[Line(line)][Column(0)]
            .set_hyperlink(Some(Hyperlink::new(Some("grammi"), FAILED_URI.to_owned())));
    }

    /// Prompt lines in grid coordinates, top to bottom. `failed` is a non-zero exit.
    pub fn prompts(&self) -> Vec<(i32, bool)> {
        let grid = self.term.grid();
        let start = -(grid.history_size() as i32);
        let end = grid.screen_lines() as i32;
        (start..end)
            .filter_map(|line| {
                let cell = &grid[Line(line)][Column(0)];
                let failed = cell.hyperlink().and_then(|link| match link.uri() {
                    PROMPT_URI => Some(false),
                    FAILED_URI => Some(true),
                    _ => None,
                })?;
                Some((line, failed))
            })
            .collect()
    }

    /// Take the events produced since the last call, in order. Never yields
    /// [`PaneEvent::Wakeup`] or [`PaneEvent::Exited`]; those come from [`Pane`].
    pub fn drain_events(&mut self) -> Vec<PaneEvent> {
        let mut events: Vec<PaneEvent> = self.events.try_iter().collect();
        events.append(&mut self.shell_events);
        events
    }

    /// Take the bytes the program expects back (DA, DSR, color queries).
    pub fn drain_replies(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for reply in self.replies.try_iter() {
            let text = match reply {
                Event::PtyWrite(text) => text,
                Event::ColorRequest(index, format) => {
                    let color = self.term.colors()[index].or(self.palette[index]);
                    format(color.unwrap_or_else(|| default_color(index)))
                }
                Event::TextAreaSizeRequest(format) => format(WindowSize {
                    num_lines: self.size.rows,
                    num_cols: self.size.cols,
                    cell_width: self.size.cell_width,
                    cell_height: self.size.cell_height,
                }),
                _ => continue,
            };
            bytes.extend_from_slice(text.as_bytes());
        }
        bytes
    }

    pub fn resize(&mut self, size: PaneSize) {
        self.size = clamp(size);
        let dims = TermSize::new(self.size.cols.into(), self.size.rows.into());
        self.term.resize(dims);
    }

    /// Copy what changed since the last call into `snapshot`, then reset damage.
    pub fn update_snapshot(&mut self, snapshot: &mut Snapshot) {
        let (rows, cols) = (self.term.screen_lines(), self.term.columns());
        let resized = snapshot.rows.len() != rows || snapshot.cols != cols;
        snapshot.damaged_rows.clear();
        match self.term.damage() {
            TermDamage::Partial(lines) if !resized => {
                snapshot.damaged_rows.extend(lines.map(|line| line.line));
            }
            _ => snapshot.damaged_rows.extend(0..rows),
        }
        snapshot.rows.resize_with(rows, Vec::new);
        snapshot.cols = cols;

        let content = self.term.renderable_content();
        let grid = self.term.grid();
        let offset = content.display_offset;
        for &row in &snapshot.damaged_rows {
            let cells = &mut snapshot.rows[row];
            cells.clear();
            cells.extend_from_slice(&grid[Line(row as i32 - offset as i32)][..]);
        }
        snapshot.below.clear();
        if offset > 0 {
            let below = Line(rows as i32 - offset as i32);
            snapshot.below.extend_from_slice(&grid[below][..]);
        }
        let cursor = content.cursor;
        let blinking = self.term.cursor_style().blinking;
        snapshot.cursor = point_to_viewport(offset, cursor.point)
            .filter(|point| point.line <= rows && cursor.shape != CursorShape::Hidden)
            .map(|point| SnapshotCursor {
                row: point.line,
                col: point.column.0,
                shape: cursor.shape,
                blinking,
            });
        snapshot.mode = content.mode;
        snapshot.display_offset = offset;
        snapshot.history_size = grid.history_size();
        snapshot.selection = content.selection;
        snapshot.colors = *content.colors;
        self.term.reset_damage();
    }

    /// Default colors (from the theme) used to answer OSC 4/10/11 queries.
    pub fn set_palette(&mut self, colors: Colors) {
        self.palette = colors;
    }

    /// Settings that can change while the pane runs: the scrollback cap (a smaller cap
    /// drops the oldest lines) and the cursor style used until the program sets one.
    /// Call [`Pane::update_snapshot`] afterwards: this sends no wake-up.
    pub fn set_options(&mut self, scrollback_lines: usize, cursor: CursorStyle) {
        self.scrollback_lines = scrollback_lines;
        self.term.set_options(Config {
            scrolling_history: scrollback_lines,
            default_cursor_style: cursor,
            ..Default::default()
        });
    }

    pub fn term(&self) -> &Term {
        &self.term
    }

    pub fn term_mut(&mut self) -> &mut Term {
        &mut self.term
    }

    /// The visible screen as text, one line per row, trailing spaces trimmed.
    /// For golden tests.
    pub fn screen_text(&self) -> String {
        let grid = self.term.grid();
        let offset = grid.display_offset() as i32;
        let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        let lines: Vec<String> = (0..grid.screen_lines() as i32)
            .map(|row| {
                let mut line = String::new();
                for cell in &grid[Line(row - offset)] {
                    if !cell.flags.intersects(spacers) {
                        line.push(cell.c);
                        line.extend(cell.zerowidth().into_iter().flatten());
                    }
                }
                line.trim_end().to_owned()
            })
            .collect();
        lines.join("\n")
    }
}

/// `alacritty_terminal` needs at least 2 columns and 1 line.
fn clamp(size: PaneSize) -> PaneSize {
    PaneSize {
        cols: size.cols.max(2),
        rows: size.rows.max(1),
        ..size
    }
}

/// xterm's colors, for queries that neither the program nor the theme answer.
fn default_color(index: usize) -> Rgb {
    const ANSI: [u32; 16] = [
        0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, //
        0x7f7f7f, 0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
    ];
    let cube = |level: usize| [0, 0x5f, 0x87, 0xaf, 0xd7, 0xff][level % 6];
    let hex = match index {
        0..=15 => ANSI[index],
        16..=231 => {
            (cube((index - 16) / 36) << 16) | (cube((index - 16) / 6) << 8) | cube(index - 16)
        }
        232..=255 => 0x010101 * (8 + 10 * (index as u32 - 232)),
        257 => ANSI[0], // background
        _ => ANSI[7],   // foreground and cursor
    };
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

/// A shell running in a PTY.
///
/// Spawning starts two threads: a reader that reads the PTY in 64 KB chunks
/// and feeds the shared [`Terminal`], and a writer that sends input and replies
/// to the PTY. Dropping the pane hangs up the child and stops both threads.
pub struct Pane {
    terminal: Arc<FairMutex<Terminal>>,
    /// Set when a `Wakeup` went out; cleared by `update_snapshot`.
    dirty: Arc<AtomicBool>,
    input: Sender<Cow<'static, [u8]>>,
    master: File,
    pid: u32,
    reader: JoinHandle<()>,
}

impl Pane {
    /// Start `config.program` in a new PTY. Events go to `sink`.
    pub fn spawn(config: PaneConfig, sink: EventSink) -> std::io::Result<Pane> {
        let (master, mut child) = pty::spawn(&config)?;
        let pid = child.id();
        let mut terminal = Terminal::new(config.size, config.scrollback_lines);
        terminal.set_options(config.scrollback_lines, config.cursor);
        let terminal = Arc::new(FairMutex::new(terminal));
        let dirty = Arc::new(AtomicBool::new(false));
        let (input, queued) = crossbeam_channel::unbounded::<Cow<'static, [u8]>>();

        // Ends once every sender is gone (pane dropped, reader done) or the PTY closes.
        thread::Builder::new().name("pty-writer".into()).spawn({
            let mut pty = master.try_clone()?;
            move || {
                for bytes in queued {
                    if pty.write_all(&bytes).is_err() {
                        break;
                    }
                }
            }
        })?;

        let reader = thread::Builder::new().name("pty-reader".into()).spawn({
            let (mut pty, terminal, dirty, input) = (
                master.try_clone()?,
                terminal.clone(),
                dirty.clone(),
                input.clone(),
            );
            move || {
                let mut buf = vec![0; 0x10000];
                loop {
                    let n = match pty.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break, // EIO: the child side is closed
                    };
                    let (events, replies) = {
                        let mut terminal = terminal.lock();
                        terminal.feed(&buf[..n]);
                        (terminal.drain_events(), terminal.drain_replies())
                    };
                    if !replies.is_empty() {
                        let _ = input.send(replies.into());
                    }
                    for event in events {
                        sink(event);
                    }
                    if !dirty.swap(true, Ordering::SeqCst) {
                        sink(PaneEvent::Wakeup);
                    }
                }
                // shortcut: a grandchild that keeps the PTY open delays this until it exits too;
                // watch the child itself (SIGCHLD or a waitpid thread) if that bites.
                let code = child.wait().ok().and_then(|status| status.code());
                sink(PaneEvent::Exited(code));
            }
        })?;

        Ok(Pane {
            terminal,
            dirty,
            input,
            master,
            pid,
            reader,
        })
    }

    /// Send input (keys, paste) to the program. Never blocks.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let _ = self.input.send(bytes.into());
    }

    /// Resize the grid (with reflow) and the PTY. Sends no [`PaneEvent::Wakeup`]:
    /// call [`Pane::update_snapshot`] afterwards.
    pub fn resize(&self, size: PaneSize) {
        self.terminal.lock().resize(size);
        pty::resize(&self.master, size);
    }

    /// Lock, copy the damaged visible rows into `snapshot`, unlock. Also re-arms
    /// [`PaneEvent::Wakeup`].
    pub fn update_snapshot(&self, snapshot: &mut Snapshot) {
        // Re-arm before copying, so output that lands during the copy sends a new Wakeup.
        self.dirty.store(false, Ordering::SeqCst);
        self.terminal.lock().update_snapshot(snapshot);
    }

    /// Run `f` with the terminal locked. Keep `f` short: the reader waits on it.
    pub fn with_terminal<R>(&self, f: impl FnOnce(&mut Terminal) -> R) -> R {
        f(&mut self.terminal.lock())
    }

    /// Process id of the child.
    pub fn pid(&self) -> u32 {
        self.pid
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        // A finished reader has reaped the child, and its pid may belong to someone else by now.
        if !self.reader.is_finished() {
            // SAFETY: a plain syscall with no memory involved.
            unsafe { libc::kill(self.pid as libc::pid_t, libc::SIGHUP) };
        }
        // `input` closes the writer channel once the reader ends too; the threads are never joined.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snapshot_has_the_line_below_the_view() {
        let size = PaneSize {
            rows: 2,
            ..PaneConfig::default().size
        };
        let mut terminal = Terminal::new(size, 100);
        let mut snapshot = Snapshot::default();
        let mut below = |terminal: &mut Terminal| {
            terminal.update_snapshot(&mut snapshot);
            let cursor = snapshot.cursor.map(|cursor| cursor.row);
            (snapshot.below.first().map(|cell| cell.c), cursor)
        };
        terminal.feed(b"a\r\nb\r\nc\r\nd");
        assert_eq!(below(&mut terminal), (None, Some(1)));
        // The cursor is on that line, then further down.
        terminal.term_mut().scroll_display(Scroll::Delta(1));
        assert_eq!(below(&mut terminal), (Some('d'), Some(2)));
        terminal.term_mut().scroll_display(Scroll::Top);
        assert_eq!(below(&mut terminal), (Some('c'), None));
    }

    #[test]
    fn a_failed_command_marks_its_prompt_line() {
        let mut terminal = Terminal::new(PaneConfig::default().size, 100);
        terminal.feed(b"\x1b]133;B\x07");
        terminal.feed(b"\r\n");
        terminal.feed(b"\x1b]133;D;1\x07");
        assert_eq!(terminal.prompts(), vec![(0, true)]);
        terminal.feed(b"\x1b]133;B\x07");
        assert_eq!(terminal.prompts(), vec![(0, true), (1, false)]);
    }
}
