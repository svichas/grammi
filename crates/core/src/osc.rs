//! OSC 7 (`file://host/path`) and OSC 133 (prompt, command, exit), scanned from
//! the same bytes the parser sees. `alacritty_terminal` ignores OSC 133.

use std::path::PathBuf;

use crate::ShellEvent;

#[derive(Default)]
pub struct Scan {
    /// `true` after an ESC that might start an OSC or end one.
    esc: bool,
    /// Collecting an OSC body.
    osc: bool,
    body: Vec<u8>,
}

impl Scan {
    /// Events completed in `bytes`. The index is the byte just after the
    /// terminator, so the parser can be fed up to there before the event is used.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<(usize, ShellEvent)> {
        let mut out = Vec::new();
        for (i, &byte) in bytes.iter().enumerate() {
            if self.esc {
                self.esc = false;
                if self.osc {
                    if byte == b'\\'
                        && let Some(event) = parse(&self.body)
                    {
                        out.push((i + 1, event));
                    }
                    self.osc = false;
                    self.body.clear();
                    continue;
                }
                if byte == b']' {
                    self.osc = true;
                    self.body.clear();
                }
                continue;
            }
            if byte == 0x1b {
                self.esc = true;
                continue;
            }
            if !self.osc {
                continue;
            }
            if byte == 0x07 {
                if let Some(event) = parse(&self.body) {
                    out.push((i + 1, event));
                }
                self.osc = false;
                self.body.clear();
                continue;
            }
            // A command line in OSC 133 C can be long; the terminator is still honored.
            if self.body.len() < 16 * 1024 {
                self.body.push(byte);
            }
        }
        out
    }
}

fn parse(body: &[u8]) -> Option<ShellEvent> {
    if body.starts_with(b"7;") {
        return cwd(body);
    }
    let text = std::str::from_utf8(body).ok()?;
    let rest = text.strip_prefix("133;")?;
    let (kind, arg) = rest.split_once(';').unwrap_or((rest, ""));
    match kind.chars().next()? {
        'A' => Some(ShellEvent::PromptStart),
        'B' => Some(ShellEvent::CommandStart),
        'C' => {
            let command = arg.trim();
            Some(ShellEvent::OutputStart {
                command: (!command.is_empty()).then(|| command.to_owned()),
            })
        }
        'D' => Some(ShellEvent::CommandFinished {
            exit_code: arg
                .split([';', '='])
                .find_map(|part| part.trim().parse().ok()),
        }),
        _ => None,
    }
}

fn cwd(body: &[u8]) -> Option<ShellEvent> {
    let text = std::str::from_utf8(body).ok()?;
    let rest = text.strip_prefix("7;file://")?;
    let (host, path) = match rest.strip_prefix('/') {
        Some(path) => (None, format!("/{path}")),
        None => {
            let (host, path) = rest.split_once('/')?;
            let host = (host != "localhost" && !host.is_empty()).then(|| host.to_owned());
            (host, format!("/{path}"))
        }
    };
    Some(ShellEvent::Cwd {
        host,
        path: PathBuf::from(decode(&path)),
    })
}

fn decode(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(hi << 4 | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(scan: &mut Scan, bytes: &[u8]) -> Vec<ShellEvent> {
        scan.push(bytes)
            .into_iter()
            .map(|(_, event)| event)
            .collect()
    }

    #[test]
    fn osc_7_reports_the_directory_across_a_split_chunk() {
        let mut scan = Scan::default();
        assert!(events(&mut scan, b"\x1b]7;file://").is_empty());
        assert_eq!(
            events(&mut scan, b"localhost/Users/me/src\x07"),
            [ShellEvent::Cwd {
                host: None,
                path: PathBuf::from("/Users/me/src"),
            }]
        );
        assert_eq!(
            events(&mut scan, b"\x1b]7;file://box.example/tmp/a%20b\x1b\\"),
            [ShellEvent::Cwd {
                host: Some("box.example".into()),
                path: PathBuf::from("/tmp/a b"),
            }]
        );
    }

    #[test]
    fn osc_133_marks_a_command() {
        let mut scan = Scan::default();
        assert_eq!(
            events(&mut scan, b"\x1b]133;A\x07\x1b]133;C;ls -la\x07"),
            [
                ShellEvent::PromptStart,
                ShellEvent::OutputStart {
                    command: Some("ls -la".into()),
                },
            ]
        );
        assert_eq!(
            events(&mut scan, b"\x1b]133;D;1\x1b\\"),
            [ShellEvent::CommandFinished { exit_code: Some(1) }]
        );
    }
}
