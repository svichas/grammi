//! The zsh integration files (`shell/zsh`), written once per process to a temp
//! directory that `ZDOTDIR` points at. The user's own files are only read.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

const FILES: &[(&str, &str)] = &[
    (".zshenv", include_str!("../../../shell/zsh/.zshenv")),
    (".zprofile", include_str!("../../../shell/zsh/.zprofile")),
    (".zshrc", include_str!("../../../shell/zsh/.zshrc")),
    (".zlogin", include_str!("../../../shell/zsh/.zlogin")),
    ("hooks.zsh", include_str!("../../../shell/zsh/hooks.zsh")),
];

/// The directory of shim files. Created on first use and kept for the process:
/// a shell may still be reading them.
pub fn install() -> io::Result<PathBuf> {
    static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut slot = DIR.lock().unwrap();
    if let Some(dir) = &*slot {
        return Ok(dir.clone());
    }
    let dir = std::env::temp_dir().join(format!("grammi-shims-{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    for (name, body) in FILES {
        fs::write(dir.join(name), body)?;
    }
    *slot = Some(dir.clone());
    Ok(dir)
}
