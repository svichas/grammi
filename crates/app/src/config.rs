//! `~/.config/myterm/config.toml` (BRIEF §5): the settings and their defaults.
//! Every key is optional; a missing one keeps its default.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The commented default config, written when Cmd+, opens a config that does not exist.
pub const TEMPLATE: &str = include_str!("../../../assets/config.toml");

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Config {
    pub font: Font,
    pub theme: Theme,
    pub window: Window,
    pub cursor: Cursor,
    pub terminal: Terminal,
    pub shell: Shell,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Font {
    /// Font family; the bundled JetBrains Mono by default.
    pub family: String,
    /// Size in points (logical pixels).
    pub size: f32,
    /// Line height as a multiple of the size.
    pub line_height: f32,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            family: "JetBrains Mono".into(),
            size: 14.0,
            line_height: 1.2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// `auto` (follows macOS light/dark), `dark`, `light`, or the name of a theme file.
    pub name: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "auto".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Window {
    /// Space around the terminal, in points.
    pub padding: f32,
    #[allow(dead_code)] // read with splits in M4
    pub dim_inactive_panes: bool,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            padding: 12.0,
            dim_inactive_panes: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Cursor {
    /// Shape until the program sets its own.
    pub style: CursorStyle,
    /// Blink by default; programs can still turn blinking on or off.
    pub blink: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    #[default]
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Terminal {
    pub scrollback_lines: usize,
    pub option_as_meta: OptionAsMeta,
    #[allow(dead_code)] // read with selection in M3
    pub copy_on_select: bool,
    #[allow(dead_code)] // read with paste in M3
    pub confirm_multiline_paste: bool,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            scrollback_lines: 10_000,
            option_as_meta: OptionAsMeta::Left,
            copy_on_select: false,
            confirm_multiline_paste: true,
        }
    }
}

/// Which Option keys act as Meta (Esc + key) instead of typing macOS's Option characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionAsMeta {
    None,
    #[default]
    Left,
    Right,
    Both,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Shell {
    pub program: PathBuf,
    /// Inject the zsh shell-integration hooks (M5).
    pub integration: bool,
}

impl Default for Shell {
    fn default() -> Self {
        Self {
            program: "/bin/zsh".into(),
            integration: true,
        }
    }
}

/// `$MYTERM_CONFIG` (tests and scripted runs), else `~/.config/myterm/config.toml`.
pub fn path() -> PathBuf {
    if let Some(path) = std::env::var_os("MYTERM_CONFIG") {
        return path.into();
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    Path::new(&home).join(".config/myterm/config.toml")
}

/// Read the config at `path`. A missing file gives the defaults.
pub fn load(path: &Path) -> Result<Config, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// The config at `path` each time it is saved: `Err` when it does not parse.
// shortcut: stub, no live reload yet; the config task fills it in.
pub fn watch(_path: PathBuf) -> iced::Subscription<Result<Config, String>> {
    iced::Subscription::none()
}

/// Open the config in the default text editor, writing [`TEMPLATE`] first if it is missing.
pub fn open(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, TEMPLATE)?;
    }
    std::process::Command::new("/usr/bin/open")
        .arg("-t")
        .arg(path)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_is_the_defaults() {
        assert_eq!(
            toml::from_str::<Config>(TEMPLATE).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn missing_keys_keep_their_defaults() {
        let config: Config =
            toml::from_str("[font]\nsize = 16\n[cursor]\nstyle = \"bar\"").unwrap();
        assert_eq!(config.font.size, 16.0);
        assert_eq!(config.font.family, "JetBrains Mono");
        assert_eq!(config.cursor.style, CursorStyle::Bar);
        assert_eq!(config.terminal, Terminal::default());
    }
}
