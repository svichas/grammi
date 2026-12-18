//! zsh history: EXTENDED_HISTORY (`: 1712345678:0;cmd`), backslash-continued
//! lines, and metafied bytes (0x83, then the byte XOR 0x20).

use crate::CommandRecord;

/// Parse a zsh history file into commands, oldest first.
pub fn parse_zsh_history(bytes: &[u8]) -> Vec<CommandRecord> {
    let bytes = unmetafy(bytes);
    let text = String::from_utf8_lossy(&bytes);
    let mut records = Vec::new();
    let mut extended: Option<CommandRecord> = None;
    let mut plain = String::new();

    for line in text.split_inclusive('\n') {
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(record) = extended_line(line) {
            flush_plain(&mut records, &mut plain);
            if let Some(done) = extended.replace(record) {
                push(&mut records, done);
            }
            continue;
        }
        if let Some(record) = extended.as_mut() {
            record.command.push('\n');
            record.command.push_str(line);
            continue;
        }
        if let Some(rest) = line.strip_suffix('\\') {
            plain.push_str(rest);
            plain.push('\n');
            continue;
        }
        plain.push_str(line);
        flush_plain(&mut records, &mut plain);
    }
    flush_plain(&mut records, &mut plain);
    if let Some(done) = extended.take() {
        push(&mut records, done);
    }
    records
}

fn unmetafy(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x83 && i + 1 < bytes.len() {
            out.push(bytes[i + 1] ^ 0x20);
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// `: <unix time>:<elapsed seconds>;command`
fn extended_line(line: &str) -> Option<CommandRecord> {
    let rest = line.strip_prefix(": ")?;
    let (stamp, command) = rest.split_once(';')?;
    let (started, elapsed) = stamp.split_once(':')?;
    let started: i64 = started.parse().ok()?;
    let elapsed: i64 = elapsed.parse().ok()?;
    Some(CommandRecord {
        command: command.to_owned(),
        cwd: None,
        exit_code: None,
        started_at: Some(started),
        finished_at: Some(started.saturating_add(elapsed)),
        host: None,
    })
}

fn flush_plain(records: &mut Vec<CommandRecord>, pending: &mut String) {
    if pending.is_empty() {
        return;
    }
    let command = std::mem::take(pending);
    push(
        records,
        CommandRecord {
            command,
            cwd: None,
            exit_code: None,
            started_at: None,
            finished_at: None,
            host: None,
        },
    );
}

fn push(records: &mut Vec<CommandRecord>, record: CommandRecord) {
    if !record.command.is_empty() {
        records.push(record);
    }
}

/// `already` is the path imported last time. A different path is imported again.
pub fn should_import(already: Option<&str>, path: &str) -> bool {
    already != Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_entries_and_plain_continuations() {
        let extended = parse_zsh_history(b": 10:2;echo one\ntwo\n: 20:0;ls\n");
        assert_eq!(extended[0].command, "echo one\ntwo");
        assert_eq!(extended[0].started_at, Some(10));
        assert_eq!(extended[0].finished_at, Some(12));
        assert_eq!(extended[1].command, "ls");
        let plain = parse_zsh_history(b"echo a\\\nb\n");
        assert_eq!(plain[0].command, "echo a\nb");
    }

    #[test]
    fn metafied_utf8_is_restored() {
        // é is C3 A9, each byte stored as Meta (0x83) plus the byte XOR 0x20.
        let mut bytes = b": 10:0;caf".to_vec();
        bytes.extend([0x83, 0xC3 ^ 0x20, 0x83, 0xA9 ^ 0x20, b'\n']);
        let records = parse_zsh_history(&bytes);
        assert_eq!(records[0].command, "café");
        assert!(records[0].cwd.is_none());
    }
}
