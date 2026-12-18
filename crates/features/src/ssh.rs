//! Named hosts from an OpenSSH config. Wildcards are skipped. `Include` is
//! followed. The file is only read.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Named `Host` entries, in the order they appear. A missing file is empty.
pub fn ssh_hosts(config: &Path) -> Vec<String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut hosts = Vec::new();
    let mut seen_names = HashSet::new();
    let mut seen_files = HashSet::new();
    read_file(
        config,
        home.as_deref(),
        &mut hosts,
        &mut seen_names,
        &mut seen_files,
        0,
    );
    hosts
}

fn read_file(
    path: &Path,
    home: Option<&Path>,
    hosts: &mut Vec<String>,
    seen_names: &mut HashSet<String>,
    seen_files: &mut HashSet<PathBuf>,
    depth: u8,
) {
    if depth > 8 {
        return;
    }
    let Ok(canon) = fs::canonicalize(path) else {
        return;
    };
    if !seen_files.insert(canon) {
        return;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    for line in logical_lines(&text) {
        let tokens = tokens(&line);
        let Some(key) = tokens.first() else {
            continue;
        };
        if key.eq_ignore_ascii_case("host") {
            for name in tokens.iter().skip(1).filter(|name| is_named(name)) {
                if seen_names.insert(name.clone()) {
                    hosts.push(name.clone());
                }
            }
        } else if key.eq_ignore_ascii_case("include") {
            for pattern in tokens.iter().skip(1) {
                for file in expand(pattern, home) {
                    read_file(&file, home, hosts, seen_names, seen_files, depth + 1);
                }
            }
        }
    }
}

/// A name you can pass to `ssh`, not a pattern.
fn is_named(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('!') && !name.contains(['*', '?', ' ', '\t'])
}

/// Join backslash-continued lines and drop `#` comments.
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for raw in text.lines() {
        let continued = raw.trim_end().ends_with('\\') && !raw.trim_end().ends_with("\\\\");
        let piece = if continued {
            raw.trim_end().trim_end_matches('\\')
        } else {
            raw
        };
        current.push_str(piece);
        if continued {
            current.push(' ');
            continue;
        }
        let line = strip_comment(&current).trim().to_owned();
        current.clear();
        if !line.is_empty() {
            lines.push(line);
        }
    }
    if !current.is_empty() {
        let line = strip_comment(&current).trim().to_owned();
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

fn strip_comment(line: &str) -> &str {
    let mut quote = false;
    for (index, byte) in line.bytes().enumerate() {
        match byte {
            b'"' => quote = !quote,
            b'#' if !quote => return &line[..index],
            _ => {}
        }
    }
    line
}

fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote = false;
    for ch in line.chars() {
        match ch {
            '"' => quote = !quote,
            ch if ch.is_whitespace() && !quote => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            ch => current.push(ch),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// `~/x` is under the home directory. A relative path is under `~/.ssh`, as in
/// OpenSSH's user config. A `*` or `?` in the file name expands to files there.
fn expand(pattern: &str, home: Option<&Path>) -> Vec<PathBuf> {
    let pattern = if let Some(rest) = pattern.strip_prefix("~/") {
        let Some(home) = home else {
            return Vec::new();
        };
        home.join(rest)
    } else {
        let path = PathBuf::from(pattern);
        if path.is_absolute() {
            path
        } else {
            let Some(home) = home else {
                return Vec::new();
            };
            home.join(".ssh").join(path)
        }
    };
    let Some(name) = pattern.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    if !name.contains(['*', '?']) {
        return vec![pattern];
    }
    let Some(parent) = pattern.parent() else {
        return Vec::new();
    };
    let Ok(dir) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut files: Vec<_> = dir
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            let matches = path.is_file()
                && path
                    .file_name()
                    .and_then(|file| file.to_str())
                    .is_some_and(|file| glob_match(name, file));
            matches.then_some(path)
        })
        .collect();
    files.sort();
    files
}

fn glob_match(pattern: &str, name: &str) -> bool {
    fn rec(pattern: &[u8], name: &[u8]) -> bool {
        match (pattern, name) {
            ([], []) => true,
            ([b'*', rest @ ..], name) => {
                rec(rest, name) || (!name.is_empty() && rec(pattern, &name[1..]))
            }
            ([b'?', rest @ ..], [_, nrest @ ..]) => rec(rest, nrest),
            ([a, prest @ ..], [b, nrest @ ..]) if a == b => rec(prest, nrest),
            _ => false,
        }
    }
    rec(pattern.as_bytes(), name.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_hosts_includes_and_globs_skip_patterns() {
        let dir = std::env::temp_dir().join(format!("myterm-ssh-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("d")).unwrap();
        fs::write(
            dir.join("extra"),
            "Host beta\nHost *\nHost !nope\n# Host hidden\n",
        )
        .unwrap();
        fs::write(dir.join("d").join("one.conf"), "Host gamma\n").unwrap();
        let config = dir.join("config");
        fs::write(
            &config,
            format!(
                "Host alpha other\n  User me\nInclude {}\nInclude {}\nHost zeta\n",
                dir.join("extra").display(),
                dir.join("d").join("*.conf").display(),
            ),
        )
        .unwrap();
        assert_eq!(
            ssh_hosts(&config),
            ["alpha", "other", "beta", "gamma", "zeta"]
        );
        assert!(ssh_hosts(Path::new("/no/such/ssh_config")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_quoted_include_and_a_continued_host_line() {
        let dir = std::env::temp_dir().join(format!("myterm-ssh2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let extra = dir.join("more config");
        fs::write(&extra, "Host delta\n").unwrap();
        let config = dir.join("config");
        fs::write(
            &config,
            format!(
                "Host continued \\\n    name\nInclude \"{}\"\n",
                extra.display()
            ),
        )
        .unwrap();
        assert_eq!(ssh_hosts(&config), ["continued", "name", "delta"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
