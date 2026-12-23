//! `~/.config/grammi/config.toml` (BRIEF §5): the settings and their defaults.
//! Every key is optional; a missing one keeps its default. [`watch`] reloads the file on
//! save, and also reports when a file in `themes/` is saved.

use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::futures::channel::mpsc::{self, UnboundedSender};
use iced::futures::{Stream, StreamExt, stream};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;

/// The commented default config, written when Cmd+, opens a config that does not exist.
pub const TEMPLATE: &str = include_str!("../../../assets/config.toml");

/// Quiet time that ends a burst of events: one save can write, rename and delete files.
const SETTLE: Duration = Duration::from_millis(80);
/// Inclusive font size limits, in points. Zoom and `font.size` share them.
pub const FONT_SIZES: (f32, f32) = (6.0, 72.0);

/// A save the watcher noticed.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    /// `config.toml` was saved.
    Config(Result<Config, String>),
    /// A theme file was saved. The config itself did not change.
    Theme,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub font: Font,
    pub theme: Theme,
    pub window: Window,
    pub cursor: Cursor,
    pub terminal: Terminal,
    pub shell: Shell,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
#[serde(default, deny_unknown_fields)]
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
#[serde(default, deny_unknown_fields)]
pub struct Window {
    /// Space around the text of each pane, in points.
    pub padding: f32,
    pub dim_inactive_panes: bool,
    /// Animate the window's own controls and scrolling. Off when macOS asks for less motion.
    pub motion: bool,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            padding: 12.0,
            dim_inactive_panes: true,
            motion: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
#[serde(default, deny_unknown_fields)]
pub struct Terminal {
    pub scrollback_lines: usize,
    pub option_as_meta: OptionAsMeta,
    pub copy_on_select: bool,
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
#[serde(default, deny_unknown_fields)]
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

/// `$GRAMMI_CONFIG` (tests and scripted runs), else `~/.config/grammi/config.toml`.
pub fn path() -> PathBuf {
    if let Some(path) = std::env::var_os("GRAMMI_CONFIG") {
        return path.into();
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    Path::new(&home).join(".config/grammi/config.toml")
}

/// Read the config at `path`. A missing file gives the defaults, and numbers out of range
/// are clamped with a warning. An error is one line, for the error bar.
pub fn load(path: &Path) -> Result<Config, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(err) => return Err(format!("{name}: {err}")),
    };
    // Not toml's Display: that is a multi-line excerpt with a caret under the error.
    let mut config: Config = toml::from_str(&text).map_err(|err| match err.span() {
        Some(span) => {
            let before = text.get(..span.start).unwrap_or_default();
            let line = before.split('\n').count();
            format!("{name} line {line}: {}", err.message())
        }
        None => format!("{name}: {}", err.message()),
    })?;
    clamp(
        "font.size",
        &mut config.font.size,
        FONT_SIZES.0,
        FONT_SIZES.1,
    );
    clamp("font.line_height", &mut config.font.line_height, 0.8, 3.0);
    clamp("window.padding", &mut config.window.padding, 0.0, 200.0);
    let lines = &mut config.terminal.scrollback_lines;
    clamp("terminal.scrollback_lines", lines, 0, 100_000); // Alacritty's own cap
    Ok(config)
}

fn clamp<T: PartialOrd + Copy + std::fmt::Display>(key: &str, value: &mut T, min: T, max: T) {
    // NaN fails both comparisons, so it becomes `min`.
    let clamped = if *value > max {
        max
    } else if *value >= min {
        return;
    } else {
        min
    };
    tracing::warn!("{key} = {value} is out of range, using {clamped}");
    *value = clamped;
}

/// The config at `path` each time it is saved, and an [`Update::Theme`] when a file in
/// `themes/` next to it is saved.
pub fn watch(path: PathBuf) -> iced::Subscription<Update> {
    iced::Subscription::run_with(path, |path| changes(path))
}

/// [`watch`] as a plain stream. It owns the watcher, so dropping it stops FSEvents, which
/// hangs up on the thread and ends it too.
fn changes(path: &Path) -> impl Stream<Item = Update> + use<> {
    let path = path.to_owned();
    // Starts at the first poll, on iced's executor: FSEvents takes a few ms to set up, and
    // iced builds subscriptions on the UI thread at launch.
    stream::once(async move {
        let (tx, rx) = mpsc::unbounded();
        let watcher = start(&path, tx)
            .inspect_err(|err| tracing::error!("cannot watch {}: {err}", path.display()))
            .ok();
        stream::unfold((watcher, rx), |(watcher, mut rx)| async move {
            Some((rx.next().await?, (watcher, rx)))
        })
    })
    .flatten()
}

/// Watches the folder of `path` and `themes/` beside it (editors save in place, by rename,
/// or by delete and create) and, once events settle, sends what changed.
// shortcut: a symlinked config reloads when the link changes, not when its target is edited
// elsewhere; also watch the target's folder if dotfile managers need it.
fn start(path: &Path, tx: UnboundedSender<Update>) -> notify::Result<RecommendedWatcher> {
    let path = std::path::absolute(path)?;
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(notify::Error::generic("not a file path"));
    };
    let name = name.to_owned();
    let themes = dir.join("themes");
    // Our own folders. Creating them means a theme file saved later is watched too.
    std::fs::create_dir_all(&themes)?;
    let (events_tx, events) = std::sync::mpsc::channel();
    let mut watcher = notify::recommended_watcher(events_tx)?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    watcher.watch(&themes, RecursiveMode::NonRecursive)?;
    // After the watch starts, so a save in between is seen as a change, not lost.
    let mut last = load(&path);
    std::thread::Builder::new()
        .name("config-watch".into())
        .spawn(move || {
            let hit = |event: &notify::Event, config: &mut bool, theme: &mut bool| {
                for path in &event.paths {
                    *config |= path.file_name() == Some(name.as_os_str());
                    // Match the parent name, not the full path: FSEvents reports the
                    // symlink-resolved path (`/private/var`), `absolute` does not.
                    let in_themes = path
                        .parent()
                        .is_some_and(|parent| parent.file_name() == Some("themes".as_ref()));
                    *theme |= in_themes && path.extension() == Some("toml".as_ref());
                }
            };
            // `recv` sleeps until an event; it fails once the watcher is dropped.
            while let Ok(event) = events.recv() {
                let (mut config, mut theme) = (false, false);
                if let Ok(event) = event {
                    hit(&event, &mut config, &mut theme);
                }
                if !config && !theme {
                    continue;
                }
                while let Ok(next) = events.recv_timeout(SETTLE) {
                    if let Ok(next) = next {
                        hit(&next, &mut config, &mut theme);
                    }
                }
                if config {
                    let loaded = load(&path);
                    if loaded != last {
                        last = loaded.clone();
                        if tx.unbounded_send(Update::Config(loaded)).is_err() {
                            return;
                        }
                        // apply() re-reads the theme, so this save covers both.
                        theme = false;
                    }
                }
                if theme && tx.unbounded_send(Update::Theme).is_err() {
                    return;
                }
            }
        })?;
    Ok(watcher)
}

/// macOS's Reduce Motion setting (System Settings, Accessibility, Motion).
// shortcut: read once at launch; use NSWorkspace's notification if a change must show at once.
pub fn reduce_motion() -> bool {
    std::process::Command::new("/usr/bin/defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        // The key is missing until someone changes the setting.
        .is_ok_and(|out| out.stdout.trim_ascii() == b"1")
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

    /// An empty folder of its own for one test.
    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("grammi-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn errors_are_one_line_with_the_line_number() {
        let dir = scratch("errors");
        let path = dir.join("config.toml");
        let load_text = |text: &str| {
            std::fs::write(&path, text).unwrap();
            load(&path).unwrap_err()
        };
        assert_eq!(
            load_text("[font]\nsize = 15\nfamliy = \"Menlo\"\n"),
            "config.toml line 3: unknown field `famliy`, expected one of `family`, `size`, `line_height`"
        );
        assert_eq!(
            load_text("[colors]\n"),
            "config.toml line 1: unknown field `colors`, expected one of `font`, `theme`, `window`, `cursor`, `terminal`, `shell`"
        );
        assert_eq!(
            load_text("# size\n[font]\nsize = \"big\"\n"),
            "config.toml line 3: invalid type: string \"big\", expected f32"
        );
        assert_eq!(
            load_text("[font\n"),
            "config.toml line 1: unclosed table, expected `]`"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn numbers_out_of_range_are_clamped() {
        let dir = scratch("clamp");
        let path = dir.join("config.toml");
        let load_text = |text: &str| {
            std::fs::write(&path, text).unwrap();
            load(&path).unwrap()
        };
        let low = load_text("font = { size = 2, line_height = nan }\nwindow.padding = -1\n");
        assert_eq!(
            [low.font.size, low.font.line_height, low.window.padding],
            [6.0, 0.8, 0.0]
        );
        let high = load_text(
            "font = { size = 99, line_height = 9 }\nwindow.padding = 1e9\n\
             terminal.scrollback_lines = 1_000_000\n",
        );
        assert_eq!(
            [high.font.size, high.font.line_height, high.window.padding],
            [72.0, 3.0, 200.0]
        );
        assert_eq!(high.terminal.scrollback_lines, 100_000);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The stream's next item; `None` once it ends. Panics if nothing comes for 5 s.
    fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
        within(stream, Duration::from_secs(5)).expect("timed out")
    }

    /// The stream's next item within `wait`, if one comes.
    fn within<S: Stream + Unpin>(stream: &mut S, wait: Duration) -> Option<Option<S::Item>> {
        use iced::futures::{channel::oneshot, executor, future};
        let (timer, timeout) = oneshot::channel::<()>();
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            let _ = timer.send(());
        });
        match executor::block_on(future::select(stream.next(), timeout)) {
            future::Either::Left((item, _)) => Some(item),
            future::Either::Right(_) => None,
        }
    }

    #[test]
    fn watch_sends_each_save_that_changes_the_config() {
        let base = scratch("watch");
        let dir = base.join("grammi");
        let path = dir.join("config.toml");
        let save = |text: &str| std::fs::write(&path, text).unwrap();
        let size = |size| {
            let mut config = Config::default();
            config.font.size = size;
            Some(Update::Config(Ok(config)))
        };
        // Nothing at the start; the folder is created and the missing file means the defaults.
        let mut changes = Box::pin(changes(&path));
        assert_eq!(within(&mut changes, Duration::from_millis(300)), None);
        assert!(dir.is_dir());

        save("[font]\nsize = 15\n");
        assert_eq!(next(&mut changes), size(15.0));
        save("[font]\nsize = 16\n"); // in place
        assert_eq!(next(&mut changes), size(16.0));
        let temp = dir.join("config.toml.tmp");
        std::fs::write(&temp, "[font]\nsize = 17\n").unwrap();
        std::fs::rename(&temp, &path).unwrap(); // atomic rename, like vim and VS Code
        assert_eq!(next(&mut changes), size(17.0));
        std::fs::remove_file(&path).unwrap();
        save("[font]\nsize = 18\n"); // delete and create
        assert_eq!(next(&mut changes), size(18.0));

        save("[font]\nsize = 18 # same\n");
        assert_eq!(within(&mut changes, Duration::from_millis(500)), None);
        save("[font]\nsize = \"big\"\n");
        let error = "config.toml line 2: invalid type: string \"big\", expected f32";
        assert_eq!(next(&mut changes), Some(Update::Config(Err(error.into()))));
        assert_eq!(within(&mut changes, Duration::from_millis(500)), None);
        drop(changes);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn saving_a_theme_file_reloads_it() {
        let base = scratch("theme");
        let dir = base.join("grammi");
        let mut changes = Box::pin(changes(&dir.join("config.toml")));
        assert_eq!(within(&mut changes, Duration::from_millis(300)), None);
        let theme = dir.join("themes/gruvbox.toml");
        assert!(theme.parent().unwrap().is_dir());
        std::fs::write(&theme, "foreground = \"#ffffff\"\n").unwrap();
        assert_eq!(next(&mut changes), Some(Update::Theme));
        // The same bytes again are still a save: the theme is re-read either way.
        std::fs::write(&theme, "foreground = \"#ffffff\"\n").unwrap();
        assert_eq!(next(&mut changes), Some(Update::Theme));
        drop(changes);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn dropping_the_watcher_ends_its_thread() {
        let dir = scratch("drop");
        let (tx, mut rx) = mpsc::unbounded();
        let watcher = start(&dir.join("config.toml"), tx).unwrap();
        drop(watcher);
        // The thread held the only sender.
        assert_eq!(next(&mut rx), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
