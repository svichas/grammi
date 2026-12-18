//! OSC 7 (`file://host/path`), scanned from the same bytes the parser sees.
//! OSC 133 is still unread; shell integration lands in M5.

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
    pub fn push(&mut self, bytes: &[u8]) -> Vec<ShellEvent> {
        let mut out = Vec::new();
        for &byte in bytes {
            if self.esc {
                self.esc = false;
                if self.osc {
                    if byte == b'\\'
                        && let Some(event) = cwd(&self.body)
                    {
                        out.push(event);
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
                if let Some(event) = cwd(&self.body) {
                    out.push(event);
                }
                self.osc = false;
                self.body.clear();
                continue;
            }
            if self.body.len() < 4096 {
                self.body.push(byte);
            }
        }
        out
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

    #[test]
    fn osc_7_reports_the_directory_across_a_split_chunk() {
        let mut scan = Scan::default();
        assert!(scan.push(b"\x1b]7;file://").is_empty());
        let events = scan.push(b"localhost/Users/me/src\x07");
        assert_eq!(
            events,
            [ShellEvent::Cwd {
                host: None,
                path: PathBuf::from("/Users/me/src"),
            }]
        );
        let events = scan.push(b"\x1b]7;file://box.example/tmp/a%20b\x1b\\");
        assert_eq!(
            events,
            [ShellEvent::Cwd {
                host: Some("box.example".into()),
                path: PathBuf::from("/tmp/a b"),
            }]
        );
    }
}
