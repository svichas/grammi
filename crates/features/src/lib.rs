//! `myterm-features`: command index, history import, fuzzy search, snippets and
//! SSH hosts. Heavy work (SQLite writes, history import, matching) runs on
//! background threads; nothing here blocks the UI thread.
//!
//! This file is the cross-crate contract. Changing a public item here needs a
//! `docs/DECISIONS.md` entry. Implemented in M5 (index, palette) and M6 (SSH).

use std::path::{Path, PathBuf};

use myterm_core::ShellEvent;

/// Identifier the UI assigns to a pane.
pub type PaneId = u64;

/// A command, recorded by shell integration or imported from history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRecord {
    pub command: String,
    pub cwd: Option<PathBuf>,
    pub exit_code: Option<i32>,
    /// Unix seconds.
    pub started_at: Option<i64>,
    /// Unix seconds.
    pub finished_at: Option<i64>,
    /// `None` for the local machine.
    pub host: Option<String>,
}

/// SQLite-backed command index (`rusqlite`, bundled).
pub struct CommandIndex {
    _private: (),
}

impl CommandIndex {
    /// Open or create the index at `path`; `":memory:"` for tests.
    pub fn open(_path: &Path) -> std::io::Result<Self> {
        todo!()
    }

    /// Record a shell-integration event from `pane`. Never blocks.
    pub fn ingest(&self, _pane: PaneId, _event: &ShellEvent) {
        todo!()
    }

    /// Seed the index from a zsh history file on a background thread.
    /// Call after the first frame.
    pub fn import_zsh_history(&self, _path: PathBuf) {
        todo!()
    }

    /// Most recent distinct commands, newest first.
    pub fn recent(&self, _limit: usize) -> Vec<CommandRecord> {
        todo!()
    }
}

/// Parse a zsh history file: EXTENDED_HISTORY lines (`: 1712345678:0;cmd`),
/// plain lines, multi-line entries (backslash-newline) and metafied bytes.
pub fn parse_zsh_history(_bytes: &[u8]) -> Vec<CommandRecord> {
    todo!()
}

/// Named `Host` entries from an ssh config, skipping wildcard patterns and
/// following `Include`. Read only.
pub fn ssh_hosts(_config: &Path) -> Vec<String> {
    todo!()
}

/// What a palette row is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemKind {
    History { cwd: Option<PathBuf>, failed: bool },
    Snippet,
    Action,
    Host,
}

/// A palette row before matching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub text: String,
}

/// A palette row after matching: `item` indexes the list given to
/// [`Finder::set_items`]; `indices` are the matched char positions in its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub item: usize,
    pub score: u32,
    pub indices: Vec<u32>,
}

/// Fuzzy matcher (`nucleo`) over palette items, matching on background threads.
pub struct Finder {
    _private: (),
}

impl Finder {
    /// `notify` is called from a worker thread when new results are ready.
    pub fn new(_notify: std::sync::Arc<dyn Fn() + Send + Sync>) -> Self {
        todo!()
    }

    pub fn set_items(&mut self, _items: Vec<Item>) {
        todo!()
    }

    /// Start matching `pattern`. Results arrive through `notify`.
    pub fn set_pattern(&mut self, _pattern: &str) {
        todo!()
    }

    /// Best matches so far, best first.
    pub fn matches(&mut self, _limit: usize) -> Vec<Match> {
        todo!()
    }
}
