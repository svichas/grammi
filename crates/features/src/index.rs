//! SQLite command index. Writes happen on one background thread; [`CommandIndex::recent`]
//! waits for that thread, so it sees every `ingest` that was sent before it.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use myterm_core::ShellEvent;
use rusqlite::{Connection, OptionalExtension};

use crate::history::{parse_zsh_history, should_import};
use crate::{CommandRecord, PaneId};

struct Live {
    cwd: Option<PathBuf>,
    host: Option<String>,
    command: Option<String>,
    started: Option<i64>,
}

enum Job {
    Event(PaneId, ShellEvent),
    Import(PathBuf),
    Recent(usize, Sender<Vec<CommandRecord>>),
}

/// SQLite-backed command index (`rusqlite`, bundled).
pub struct CommandIndex {
    tx: Sender<Job>,
}

impl CommandIndex {
    /// Open or create the index at `path`; `":memory:"` for tests.
    pub fn open(path: &Path) -> io::Result<Self> {
        if path != Path::new(":memory:")
            && let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path).map_err(io::Error::other)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS commands (
                id INTEGER PRIMARY KEY,
                command TEXT NOT NULL,
                cwd TEXT,
                exit_code INTEGER,
                started_at INTEGER,
                finished_at INTEGER,
                host TEXT
            );
            CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);",
        )
        .map_err(io::Error::other)?;
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("command-index".into())
            .spawn(move || worker(conn, rx))?;
        Ok(Self { tx })
    }

    /// Record a shell-integration event from `pane`. Never blocks.
    pub fn ingest(&self, pane: PaneId, event: &ShellEvent) {
        let _ = self.tx.send(Job::Event(pane, event.clone()));
    }

    /// Seed the index from a zsh history file on the index thread.
    /// A path that was already imported is skipped. Call after the first frame.
    pub fn import_zsh_history(&self, path: PathBuf) {
        let _ = self.tx.send(Job::Import(path));
    }

    /// Most recent distinct commands, newest first.
    pub fn recent(&self, limit: usize) -> Vec<CommandRecord> {
        let (reply, rx) = mpsc::channel();
        if self.tx.send(Job::Recent(limit, reply)).is_err() {
            return Vec::new();
        }
        rx.recv().unwrap_or_default()
    }
}

fn worker(conn: Connection, rx: Receiver<Job>) {
    let mut live: HashMap<PaneId, Live> = HashMap::new();
    while let Ok(job) = rx.recv() {
        match job {
            Job::Event(pane, event) => apply(&conn, &mut live, pane, event),
            Job::Import(path) => import(&conn, &path),
            Job::Recent(limit, reply) => {
                let _ = reply.send(recent(&conn, limit));
            }
        }
    }
}

fn apply(conn: &Connection, live: &mut HashMap<PaneId, Live>, pane: PaneId, event: ShellEvent) {
    let state = live.entry(pane).or_insert(Live {
        cwd: None,
        host: None,
        command: None,
        started: None,
    });
    match event {
        ShellEvent::Cwd { host, path } => {
            state.host = host;
            state.cwd = Some(path);
        }
        ShellEvent::OutputStart { command } => {
            state.command = command.filter(|command| !command.is_empty());
            state.started = Some(now());
        }
        ShellEvent::CommandFinished { exit_code } => {
            let Some(command) = state.command.take() else {
                return;
            };
            let started = state.started.take();
            let finished = now();
            let _ = conn.execute(
                "INSERT INTO commands (command, cwd, exit_code, started_at, finished_at, host)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (
                    command,
                    state
                        .cwd
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned()),
                    exit_code,
                    started,
                    finished,
                    state.host.clone(),
                ),
            );
        }
        ShellEvent::PromptStart | ShellEvent::CommandStart => {}
    }
}

fn import(conn: &Connection, path: &Path) {
    let key = path.to_string_lossy();
    let already: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'zsh_history'",
            [],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if !should_import(already.as_deref(), &key) {
        return;
    }
    let Ok(bytes) = fs::read(path) else {
        return;
    };
    let records = parse_zsh_history(&bytes);
    let _ = conn.execute_batch("BEGIN");
    for record in records {
        let _ = conn.execute(
            "INSERT INTO commands (command, cwd, exit_code, started_at, finished_at, host)
             VALUES (?1, NULL, NULL, ?2, ?3, NULL)",
            (record.command, record.started_at, record.finished_at),
        );
    }
    let _ = conn.execute(
        "INSERT INTO meta (key, value) VALUES ('zsh_history', ?1)
         ON CONFLICT(key) DO UPDATE SET value = ?1",
        [&key as &str],
    );
    let _ = conn.execute_batch("COMMIT");
}

fn recent(conn: &Connection, limit: usize) -> Vec<CommandRecord> {
    let Ok(mut statement) = conn.prepare(
        "SELECT command, cwd, exit_code, started_at, finished_at, host
         FROM commands
         WHERE id IN (SELECT MAX(id) FROM commands GROUP BY command)
         ORDER BY id DESC
         LIMIT ?1",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = statement.query_map([limit as i64], |row| {
        let cwd: Option<String> = row.get(1)?;
        Ok(CommandRecord {
            command: row.get(0)?,
            cwd: cwd.map(PathBuf::from),
            exit_code: row.get(2)?,
            started_at: row.get(3)?,
            finished_at: row.get(4)?,
            host: row.get(5)?,
        })
    }) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok).collect()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_a_command_and_keeps_the_latest_of_each() {
        let index = CommandIndex::open(Path::new(":memory:")).unwrap();
        let cwd = ShellEvent::Cwd {
            host: None,
            path: PathBuf::from("/tmp"),
        };
        index.ingest(1, &cwd);
        index.ingest(
            1,
            &ShellEvent::OutputStart {
                command: Some("ls".into()),
            },
        );
        index.ingest(1, &ShellEvent::CommandFinished { exit_code: Some(0) });
        index.ingest(
            1,
            &ShellEvent::OutputStart {
                command: Some("ls".into()),
            },
        );
        index.ingest(1, &ShellEvent::CommandFinished { exit_code: Some(2) });
        let recent = index.recent(10);
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].command, "ls");
        assert_eq!(recent[0].exit_code, Some(2));
        assert_eq!(recent[0].cwd.as_deref(), Some(Path::new("/tmp")));
    }

    #[test]
    fn history_is_imported_once() {
        let dir = std::env::temp_dir().join(format!("myterm-hist-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("history");
        fs::write(&file, ": 10:0;echo hi\n: 20:0;pwd\n").unwrap();
        let index = CommandIndex::open(Path::new(":memory:")).unwrap();
        index.import_zsh_history(file.clone());
        index.import_zsh_history(file);
        let recent = index.recent(10);
        let commands: Vec<_> = recent
            .iter()
            .map(|record| record.command.as_str())
            .collect();
        assert_eq!(commands, ["pwd", "echo hi"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
