//! `--script <file>`: typed input for unattended `--screenshot` runs.
//!
//! One step per line. `sleep <ms>` waits; any other line is typed as-is, with no
//! newline added, after expanding `\n`, `\r`, `\e` (Esc), `\t` and `\\`.
//! So `ls -la\n` runs a command and `printf '\\e[1mbold\\n'\n` types shell escapes.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use iced::futures::channel::mpsc::UnboundedSender;

use crate::Message;

/// Output must be quiet this long before the script starts and before it ends.
const IDLE: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Type(Vec<u8>),
    Sleep(Duration),
}

pub fn parse(src: &str) -> Vec<Step> {
    src.lines()
        .filter(|line| !line.is_empty())
        .map(
            |line| match line.strip_prefix("sleep ").map(|ms| ms.trim().parse()) {
                Some(Ok(ms)) => Step::Sleep(Duration::from_millis(ms)),
                _ => Step::Type(unescape(line)),
            },
        )
        .collect()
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
            match step {
                Step::Sleep(duration) => thread::sleep(duration),
                Step::Type(bytes) => drop(tx.unbounded_send(Message::Input(bytes))),
            }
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
    fn unknown_escapes_and_trailing_backslash_stay() {
        assert_eq!(unescape(r"a\qb\"), br"a\qb\");
    }
}
