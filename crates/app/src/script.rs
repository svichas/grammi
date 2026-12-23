//! `--script <file>`: typed input for unattended `--screenshot` runs.
//!
//! One step per line:
//! - `sleep <ms>` waits.
//! - `scroll <lines>` scrolls as the wheel does outside mouse reporting: down by `lines`,
//!   or up into history when negative. On the alternate screen (less, man) it sends arrow keys.
//! - `key <name>` presses one key: `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`,
//!   `PageDown`, `Insert`, `Delete`, `Enter`, `Tab`, `Escape`, `Backspace` or `F1` to `F12`.
//! - `action <name>` runs an app action, e.g. `zoom_in` (the names are in [`crate::actions`]).
//! - Any other line is typed as-is, with no newline added, after expanding `\n`, `\r`,
//!   `\e` (Esc), `\t` and `\\`. So `ls -la\n` runs a command and `printf '\\e[1mbold\\n'\n`
//!   types shell escapes.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use iced::futures::channel::mpsc::UnboundedSender;
use iced::keyboard::key::Named;

use crate::Message;
use crate::actions::Action;

/// Output must be quiet this long before the script starts and before it ends.
const IDLE: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Type(Vec<u8>),
    Sleep(Duration),
    /// Lines down; negative is up, into history.
    Scroll(i32),
    Key(Named),
    Action(Action),
}

/// Parses a script. A line that isn't a valid directive is typed.
pub fn parse(src: &str) -> Vec<Step> {
    src.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (directive, arg) = line.split_once(' ').unwrap_or((line, ""));
            let arg = arg.trim();
            match directive {
                "sleep" => arg
                    .parse()
                    .ok()
                    .map(|ms| Step::Sleep(Duration::from_millis(ms))),
                "scroll" => arg.parse().ok().map(Step::Scroll),
                "key" => key(arg).map(Step::Key),
                "action" => Action::from_name(arg).map(Step::Action),
                _ => None,
            }
            .unwrap_or_else(|| Step::Type(unescape(line)))
        })
        .collect()
}

/// The key `key <name>` names: iced's name for it, without `Arrow` (`Up` for `ArrowUp`).
fn key(name: &str) -> Option<Named> {
    #[rustfmt::skip]
    let keys = [
        Named::ArrowUp, Named::ArrowDown, Named::ArrowLeft, Named::ArrowRight, Named::Home,
        Named::End, Named::PageUp, Named::PageDown, Named::Insert, Named::Delete, Named::Enter,
        Named::Tab, Named::Escape, Named::Backspace, Named::F1, Named::F2, Named::F3, Named::F4,
        Named::F5, Named::F6, Named::F7, Named::F8, Named::F9, Named::F10, Named::F11, Named::F12,
    ];
    keys.into_iter()
        .find(|key| format!("{key:?}").trim_start_matches("Arrow") == name)
}

fn unescape(line: &str) -> Vec<u8> {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let escaped = match (c, chars.peek()) {
            ('\\', Some('n')) => '\n',
            ('\\', Some('r')) => '\r',
            ('\\', Some('e')) => '\x1b',
            ('\\', Some('t')) => '\t',
            ('\\', Some('\\')) => '\\',
            _ => {
                out.push(c);
                continue;
            }
        };
        chars.next();
        out.push(escaped);
    }
    out.into_bytes()
}

/// Once the shell has printed something and gone quiet, types `steps`, waits for
/// the output to settle, then sends [`Message::ScriptDone`]. `output` counts pane events.
pub fn run(steps: Vec<Step>, tx: UnboundedSender<Message>, output: Arc<AtomicU64>) {
    thread::spawn(move || {
        // shortcut: first quiet output, not the first prompt, so a slow silent .zshrc needs a
        // leading `sleep <ms>` line; wait for the OSC 133 prompt marker in M5.
        settle(&output);
        for step in steps {
            let message = match step {
                Step::Sleep(duration) => {
                    thread::sleep(duration);
                    continue;
                }
                Step::Type(bytes) => Message::Input(bytes),
                // The wheel counts lines up, the script down.
                Step::Scroll(lines) => Message::Glide(-lines as f32),
                Step::Key(key) => Message::Key(key),
                Step::Action(action) => Message::Action(action),
            };
            let _ = tx.unbounded_send(message);
        }
        settle(&output);
        let _ = tx.unbounded_send(Message::ScriptDone);
    });
}

/// Blocks until there has been output and then none for [`IDLE`].
fn settle(output: &AtomicU64) {
    loop {
        let seen = output.load(Ordering::Relaxed);
        thread::sleep(IDLE);
        if seen != 0 && output.load(Ordering::Relaxed) == seen {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sleeps_text_and_escapes() {
        let steps = parse("sleep 250\nls -la\\n\n\n\\e[A\\r\nprintf '\\\\e[1m'\\n\nsleep soon\n");
        assert_eq!(
            steps,
            [
                Step::Sleep(Duration::from_millis(250)),
                Step::Type(b"ls -la\n".to_vec()),
                Step::Type(b"\x1b[A\r".to_vec()),
                Step::Type(b"printf '\\e[1m'\n".to_vec()),
                Step::Type(b"sleep soon".to_vec()),
            ]
        );
    }

    #[test]
    fn parses_scroll_and_key_directives() {
        let steps = parse(
            "scroll -100\nscroll 20\nkey Up\nkey F12\nkey PageDown\nkey Nope\nscroll up\naction zoom_in\naction nope\n",
        );
        assert_eq!(
            steps,
            [
                Step::Scroll(-100),
                Step::Scroll(20),
                Step::Key(Named::ArrowUp),
                Step::Key(Named::F12),
                Step::Key(Named::PageDown),
                Step::Type(b"key Nope".to_vec()),
                Step::Type(b"scroll up".to_vec()),
                Step::Action(Action::ZoomIn),
                Step::Type(b"action nope".to_vec()),
            ]
        );
    }

    #[test]
    fn unknown_escapes_and_trailing_backslash_stay() {
        assert_eq!(unescape(r"a\qb\"), br"a\qb\");
    }
}
