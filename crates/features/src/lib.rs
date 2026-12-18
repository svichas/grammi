//! `myterm-features`: command index, history import, fuzzy search, snippets and
//! SSH hosts. Heavy work (SQLite writes, history import, matching) runs on
//! background threads; nothing here blocks the UI thread except
//! [`CommandIndex::recent`], which waits for the index thread to answer.
//!
//! This file is the cross-crate contract. Changing a public item here needs a
//! `docs/DECISIONS.md` entry. SSH hosts land in M6.

use std::path::{Path, PathBuf};

mod finder;
mod history;
mod index;

pub use finder::Finder;
pub use history::parse_zsh_history;
pub use index::CommandIndex;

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

/// One command per line. Blank lines and `#` comments are skipped.
/// A missing file is an empty list.
pub fn load_snippets(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// Named `Host` entries from an ssh config, skipping wildcard patterns and
/// following `Include`. Read only. Implemented in M6.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_skip_blanks_and_comments() {
        let dir = std::env::temp_dir().join(format!("myterm-snip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("snippets");
        std::fs::write(&path, "# note\n\ngit status\n").unwrap();
        assert_eq!(load_snippets(&path), ["git status"]);
        assert!(load_snippets(Path::new("/no/such/snippets")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
