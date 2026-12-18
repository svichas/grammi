//! The repository a folder is in, asked of `/usr/bin/git`. Read only: nothing is
//! written, and the index lock is never taken.

use std::path::Path;
use std::process::Command;

/// What the title strip shows for a folder inside a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStatus {
    /// The branch, or the short commit when HEAD is detached.
    pub branch: String,
    /// A tracked file changed, or there is an untracked one.
    pub dirty: bool,
    /// Commits the upstream does not have, and commits only it has.
    pub ahead: u32,
    pub behind: u32,
}

/// `None` outside a repository. Waits on a process: call it off the UI thread.
pub fn git_status(dir: &Path) -> Option<GitStatus> {
    git(dir, &["status", "--porcelain=v2", "--branch"]).map(|out| parse_status(&out))
}

/// `git switch <branch>` for every local branch but the current one, newest commit first.
pub fn git_switches(dir: &Path) -> Vec<String> {
    let refs = git(
        dir,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(HEAD)%(refname:short)",
            "refs/heads",
        ],
    );
    refs.unwrap_or_default()
        .lines()
        // `%(HEAD)` is `*` on the current branch and a space on the others. A name that
        // starts with `-` would be read as an option.
        .filter_map(|line| line.strip_prefix(' '))
        .filter(|name| !name.starts_with('-'))
        .map(|name| format!("git switch {}", quote(name)))
        .collect()
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    // No process per prompt outside a repository.
    // shortcut: a `.git` here means git is installed; without the Command Line Tools
    // `/usr/bin/git` asks to install them. Check `xcode-select -p` if that is reported.
    dir.ancestors().find(|dir| dir.join(".git").exists())?;
    let out = Command::new("/usr/bin/git")
        // The user's own git command may hold, or want, the index lock.
        .arg("--no-optional-locks")
        // A repository's config can name a program here, and status would run it.
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `git status --porcelain=v2 --branch`: `#` header lines, then one line per changed file.
fn parse_status(out: &str) -> GitStatus {
    let mut status = GitStatus::default();
    let mut commit = "";
    for line in out.lines() {
        if let Some(head) = line.strip_prefix("# branch.head ") {
            status.branch = head.to_owned();
        } else if let Some(oid) = line.strip_prefix("# branch.oid ") {
            commit = oid;
        } else if let Some(counts) = line.strip_prefix("# branch.ab ") {
            let mut counts = counts
                .split(' ')
                .map(|n| n.trim_start_matches(['+', '-']).parse().unwrap_or(0));
            status.ahead = counts.next().unwrap_or(0);
            status.behind = counts.next().unwrap_or(0);
        } else if !line.starts_with('#') {
            status.dirty = true;
        }
    }
    if status.branch == "(detached)" {
        status.branch = commit.chars().take(7).collect();
    }
    status
}

/// `name` as one shell word. A branch fetched from someone's pull request can hold `$(...)`.
fn quote(name: &str) -> String {
    if name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
    {
        name.to_owned()
    } else {
        format!("'{}'", name.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_branch_counts_and_changes() {
        let clean = "# branch.oid 8ae435f0000\n# branch.head main\n\
                     # branch.upstream origin/main\n# branch.ab +2 -1\n";
        let status = parse_status(clean);
        assert_eq!(
            status,
            GitStatus {
                branch: "main".into(),
                dirty: false,
                ahead: 2,
                behind: 1,
            }
        );
        let detached = "# branch.oid 8ae435f0000\n# branch.head (detached)\n? new.txt\n";
        let status = parse_status(detached);
        assert_eq!(status.branch, "8ae435f");
        assert!(status.dirty);
    }

    #[test]
    fn quotes_names_the_shell_would_expand() {
        assert_eq!(quote("feature/a-b_1.2"), "feature/a-b_1.2");
        assert_eq!(quote("$(touch${IFS}x)"), "'$(touch${IFS}x)'");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    /// Runs the real `/usr/bin/git`, with the user's own config left out.
    #[test]
    fn asks_a_real_repository() {
        let dir = std::env::temp_dir().join(format!("myterm-git-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(git_status(&dir), None);
        let run = |args: &[&str]| {
            let ok = Command::new("/usr/bin/git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q", "-b", "trunk"]);
        run(&["commit", "-q", "--allow-empty", "-m", "first"]);
        run(&["branch", "other"]);
        let status = git_status(&dir).unwrap();
        assert_eq!((status.branch.as_str(), status.dirty), ("trunk", false));
        assert_eq!(git_switches(&dir), ["git switch other"]);
        std::fs::write(dir.join("new.txt"), "x").unwrap();
        assert!(git_status(&dir.join(".")).unwrap().dirty);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
