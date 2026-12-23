# Decisions

Newest last. Each entry: what, why, and what it replaces from the brief, if anything.

## D1. Package names differ from directory names (2026-12-18)
Directories follow the brief (`crates/core`, `crates/features`, `crates/app`). Packages are `grammi-core`, `grammi-features` and `grammi`, because a crate named `core` would shadow Rust's built-in `core`.

## D2. Toolchain is x86_64 under Rosetta, for now (2026-12-18)
The Mac is Apple Silicon, but the installed Rust (Homebrew 1.99.0, `/usr/local`) is an x86_64 build, so binaries are x86_64 and run under Rosetta. That breaks "built natively" (BRIEF §2) and skews the §3 budgets. The code doesn't depend on the architecture. Work goes on with this toolchain; budgets are measured once a native `aarch64-apple-darwin` toolchain (rustup) is installed. Brew bottles failed to install here, so `cargo-deny` and `hyperfine` were built with `cargo install` into `~/.cargo/bin`; `scripts/check.sh` puts that on `PATH`.

## D3. Extra permissive licenses allowed (2026-12-18)
Besides the brief's list, `deny.toml` allows `Unicode-3.0` (ICU4X data crates and `unicode-ident`, pulled in by iced's text stack), `CC0-1.0` (`hexf-parse`, via `naga`) and `Apache-2.0 WITH LLVM-exception` (`rustix`). All three are permissive.

## D4. Core reports events through one callback per pane (2026-12-18)
The brief has the reader thread send OSC events to `features` over a channel. Instead, every pane event (shell markers included) goes to the pane's `EventSink` callback, and the app forwards `PaneEvent::Shell` to `CommandIndex::ingest`, which queues it on its own thread. This keeps `core` independent of `features`, gives the UI the same events (titles, cwd, prompt marks), and still never blocks the reader.

## D5. `core` exposes a PTY-less `Terminal` (2026-12-18)
`Terminal` (parser + `alacritty_terminal::Term` + OSC scanner) is public so golden tests and `criterion` benches can feed recorded bytes without a PTY. `Pane` is a PTY plus threads around an `Arc<FairMutex<Terminal>>`.

## D6. Snapshot uses `alacritty_terminal` types (2026-12-18)
`core` re-exports `alacritty_terminal`, and `Snapshot` holds its `Cell`, `Colors`, `TermMode` and `SelectionRange` instead of our own copies. The app needs those types anyway, and there is no conversion cost.

## D7. iced feature set (2026-12-18)
`iced` 0.14 with `wgpu`, `thread-pool`, `crisp`, `web-colors`, `advanced`, `canvas`; no `tiny-skia` (Metal is always there on macOS 13+), no X11/Wayland.

## D8. Guard against an `alacritty_terminal` scrolled-view bug (2026-12-18)
In `alacritty_terminal` 0.26, `Grid::scroll_up` adds to `display_offset` for every scroll of a region that starts below the top (DECSTBM), even though nothing enters the history. With the user scrolled back, the view drifts, and once the offset passes the history, indexing goes out of bounds. That crashes the app (`panic = "abort"`). `Terminal::feed` now keeps a scrolled-back view where it was, moving it only by the history that was actually added, and never past the history. When the history is already full the drift can't be told apart from real scrolls, so only the bounds are kept there (and alacritty's own cap already holds them). Regression test: `scroll_region_below_the_top_leaves_a_scrolled_back_view`. Remove the guard once upstream moves the offset only for regions that start at the top.

## D9. M2 interfaces: cursor options in core, config, theme and look in the app (2026-12-18)
- Core: `PaneConfig.cursor` (the default `CursorStyle`), `Terminal::set_options(scrollback_lines, cursor)` for live config changes, and `SnapshotCursor.blinking`. The program's DECSCUSR still wins over the default, as in Alacritty.
- App: `config::Config` mirrors the brief's §5 example, with every key optional (`#[serde(default)]`). `assets/config.toml` is the template that Cmd+, writes when no config exists, and a test pins it to `Config::default()`. `theme::Theme` holds foreground, background, cursor and ANSI 0–15. A program's OSC colors win over the theme, and the cursor keeps the theme's color until OSC 12. `terminal::Look` (font, size with zoom, line height, theme, blink phase) is what the renderer draws with.
- `Action` is the one list of app commands. Keys, `--script` (`action <name>`) and, from M5, the palette run them by name. The Cmd shortcuts come from `keyboard::listen`, which sees only the keys the terminal left alone.
- Cursor blink is a thread ticking every 530 ms. It runs only while the window has focus and the cursor asks to blink, so idle CPU stays at zero by default.
- JetBrains Mono 2.304 (OFL-1.1): the four static TTFs from JetBrains' GitHub release, in `assets/fonts` with `OFL.txt` and `AUTHORS.txt`, about 1.1 MB, loaded at startup with `application.font`.
- `--focused` draws as if the window had focus without taking it, so unattended screenshot runs show real cursor shapes and never steal the keyboard from the user.

## D10. Startup: shell and font scan at boot; the budget waits for a native build (2026-12-18)
Timestamps for each phase (x86_64 under Rosetta, warm): process to `boot` ~50 ms (winit/NSApplication), window + wgpu device + pipelines ~100–140 ms, first draws ~10–20 ms. zsh with an empty config needs ~60 ms to its first output, and the system font scan ~15–25 ms. Both used to run *after* the window and GPU were up.
- The shell now starts at boot, and its events wait in the app's channel until the subscription runs. The system font scan starts on a thread at boot (`iced::advanced::graphics::text::font_system`), so both overlap the GPU setup.
- `--bench-startup` exits with `process::exit` on the first frame with shell output, so hyperfine times launch to the first prompt drawn and not the teardown.
- Result: mean 364 ms → ~200 ms (hyperfine, 20 runs, machine under load). The rest is winit/AppKit plus wgpu/Metal setup, all running translated under Rosetta.
- Proposal: keep the 150 ms target, and measure it on a native arm64 toolchain (rustup), which is still pending (D2). If a native build still misses it, profile the wgpu setup (adapter and device request, pipeline compilation) before changing the number.

## D11. Themes; dim text fades toward the background (2026-12-18)
- The built-in `dark` is the M1 palette, which already met the contrast floors. `light` is new: the same hues, deepened to read on #f7f8fa. Tests enforce WCAG floors on both: foreground ≥ 7, ANSI colors and cursor ≥ 4.5, bright black ≥ 3 and quieter than the foreground. Exempt are the colors meant to match the background: black on dark, white and bright white on light.
- `auto` follows macOS (`Light` → light, `Dark` or unknown → dark). Any other name is `<config dir>/themes/<name>.toml` (`[normal]`/`[bright]` tables, `#rrggbb`, optional `cursor`). The example `assets/themes/gruvbox-dark.toml` is Gruvbox Dark (MIT). Errors are one line with a line number, for the error bar.
- Dim (SGR 2) moves a color a third of the way toward the background, as kitty, iTerm2 and Ghostty do, instead of darkening it toward black as Alacritty does. Darkening made dim text *darker* than normal text on the light theme. Dim bright colors fade too, instead of turning into the normal colors.
- The theme's colors go to the core with `Terminal::set_palette`, so OSC 4/10/11 queries (vim's background detection, for example) get the theme's real colors.

## D12. notify 8, not 9 (2026-12-18)
notify 9's FSEvents thread wakes every 0.5 s to check a stop flag: about 80 context switches per 5 s while idle. notify 8.2.1 sleeps until an event, so the idle CPU budget holds. Risk: 8.2.1 panics on an FSEvents flag it does not know or on a path that isn't UTF-8, and with `panic = "abort"` that closes the app. Neither can happen on current macOS (no newer flags; APFS names are UTF-8). Revisit when notify 9 stops polling. The watcher creates `~/.config/grammi/` if it is missing (our own folder), so the bench scripts set `GRAMMI_CONFIG` to a temp file.

## D13. Missing fonts use Menlo; strokes are one physical pixel (2026-12-18)
- `terminal::font` keeps the configured family when it is bundled or installed, and uses Menlo otherwise. A missing name would fall through to a proportional face (cosmic-text tries `.SF NS` before Menlo) and the columns would drift. Bundled names are read from the font bytes, so the default family does not wait on the system font scan (D10). Emoji and CJK still use cosmic-text's own fallback list, which on macOS includes Menlo and Apple Color Emoji.
- Row height snaps to whole physical pixels. Underlines, cursors and box lines are about 1/20 em thick and at least one physical pixel. Powerline arrows U+E0B0–U+E0B3 are covered pixel rows, so they meet the next cell at line height 1.2. Column edges snap on their own, so a cell can be one physical pixel narrower than its neighbor; the glyphs stay on the font's advance. `draw` logs its CPU time at `grammi::render` (building quads and text, not the GPU).
- The cell cache includes the window scale. A zoom rebuilds the view, the widget remeasures before the paint, and iced applies the resize in that same pass, so the frame is not drawn on the old cell size.

## D14. Theme files reload on save (2026-12-18)
The config watcher also watches `themes/` beside the config, on the same notify 8 watcher (D12), so idle CPU does not grow a second thread. Saving a theme file re-reads the active theme. A `config.toml` error stays on the bar; a theme error replaces it until the file parses. FSEvents reports the symlink-resolved path (`/private/var`, not `/var`), so a theme file is matched by its parent directory's name.

## D15. Workspace rust-version is 1.88 (2026-12-18)
iced 0.14 requires Rust 1.88. The workspace said 1.85, which is below what it actually builds with.

## D16. Selection, paste, search and links use the terminal grid (2026-12-18)
- Mouse selection is `alacritty_terminal`'s: drag, double-click word, triple-click line, Option-drag block. The view inverts the cells in the selection range. Copy is Cmd+C; `copy_on_select` copies on mouse-up.
- Paste is Cmd+V. A newline asks first when `confirm_multiline_paste` is on. Bracketed-paste mode wraps the text; otherwise newlines become carriage returns.
- OSC 52 copy is Alacritty's default (`OnlyCopy`): vim and tmux can set the clipboard, and they cannot read it. That is the event `ClipboardStore` already produced; the app writes it to the system clipboard.
- Cmd+F selects the match (plain text, or a regex). Cmd+click opens an OSC 8 link or a typed `http`, `https` or `mailto` URL with `/usr/bin/open`. Other schemes are ignored.

## D19. SSH is `/usr/bin/ssh` plus the user's config (2026-12-18)
Named `Host` lines in `~/.ssh/config` are read, not written. Patterns (`*`, `?`, a leading `!`) are skipped. `Include` is followed, including a `*` in the file name; a relative path is under `~/.ssh`, and `~/` is the home directory. Choosing a host in the palette runs `/usr/bin/ssh` with that name as its only argument, in a new tab (Enter) or a split to the right (Shift+Enter). The pane's title is that host at once, with a dot on the tab; a later OSC 7 from the server can replace the name. OSC 52 already passes through the PTY, so copying from vim on the server needs nothing local. Prompt marks and the remote folder need `shell/remote.zsh` sourced from the server's own `~/.zshrc`. We never speak SSH, and we never read keys.

## D18. Shell integration, the command index and the palette (2026-12-18)
- `ZDOTDIR` points at a temp copy of `shell/zsh` (one directory per process). Each shim sources the user's file. The `.zshrc` shim restores `ZDOTDIR` *before* the user's rc, because oh-my-zsh and others read `ZDOTDIR` and stall if it still points at the temp directory. `.zlogin` and child shells then see the user's directory. A non-interactive `zsh -c` restores it in `.zshenv`. Nothing is written into the user's files.
- The precmd and preexec hooks are prepended, not appended. `add-zsh-hook` would run them after oh-my-zsh, powerlevel10k or starship and `$?` would no longer be the command's exit code. `zle-line-init` is wrapped so an existing one still runs. OSC 133 is `A` (prompt), `B` (line editor, after the prompt is drawn), `C` (command text) and `D` (exit). OSC 7 is the folder.
- `B` and `C` set a hyperlink `grammi://prompt` on column 0. A non-zero `D` changes the latest of those to `grammi://fail`. A real hyperlink on that cell is left alone. Cmd+click ignores both URIs. The marks live on the cells, so they follow the grid when it scrolls, including once the scrollback is full. `Terminal::prompts` reads them. That is the new public surface, plus `PROMPT_URI`, `FAILED_URI` and `load_snippets`.
- The command index is SQLite (`rusqlite` bundled) on one thread, opened after the first frame so it is not part of startup. `recent` waits for that thread and returns the newest row of each distinct command. `~/.zsh_history` is imported once per path. Snippets are lines in `snippets` beside `config.toml` (`#` comments skipped).
- Cmd+K inserts a history row or a snippet with no newline, and runs an action. SSH hosts stay `todo!()` until M6. `nucleo` and `nucleo-matcher` are MPL-2.0; `deny.toml` allows that license for those two crates only, because the brief requires `nucleo` and the permissive list does not include MPL.
- `rusqlite` 0.40 bundles SQLite before 3.54.0 (RUSTSEC-2026-0459). 0.41 fixes it and needs Rust 1.89, above the workspace's 1.88 (D15). The bug needs a crafted WAL beside a database file. The index only opens the file it created under the config directory, so the advisory is ignored until the Rust version can move.

## D17. Tabs hold a pane grid; OSC 7 sets the folder for the next shell (2026-12-18)
A tab is an iced `pane_grid`. Cmd+D splits right, Cmd+Shift+D splits down, and dragging a divider resizes. Cmd+Shift+Enter zooms the focused pane. The tab bar is always visible. The active tab is a soft chip in the theme colors, and a tab's close button shows while the pointer is on it. A new shell starts in the focused pane's directory once OSC 7 has reported it (`file://host/path`, percent-decoded). Until the shell integration in M5, zsh does not send OSC 7, so a new tab still starts in the home directory. The tab's title is the user's name if they set one, else a remote host, else the program's OSC title, else the folder name.

## D20. Git is `/usr/bin/git`, asked once per prompt (2026-12-18)
- Each tab shows its focused pane's branch beside the label (the short commit when detached), `*` when a file is changed or untracked, and `↑n ↓n` against the upstream. It is a pill in the theme's green when clean and yellow with changes, on a tint of that color. No new bar (BRIEF §5).
- OSC 7 arrives with every prompt, so each prompt asks `git status --porcelain=v2 --branch` on a thread and the answer comes back as a message. Nothing polls, so idle CPU is unchanged, and a change made outside the pane shows at its next prompt. A late answer to an older question is dropped. A folder with no `.git` above it starts no process. A remote pane (OSC 7 from another host) is not asked.
- Git runs with `--no-optional-locks`, so it never holds the index lock against the user's own command, and with `core.fsmonitor=false`, because a repository's config can name a program there and status would run it. A `clean` filter in a repository's config can still run, as it does for any git prompt.
- The same pill is drawn at the right end of the line being typed: the cursor's row, between OSC 133 `B` and `C`. It is paint over the grid, not cells, so it is never selected or copied and the shell does not know about it. It is drawn only over blank cells, so typed text or the user's own right prompt hides it.
- Cmd+K lists the other local branches, newest commit first, as `git switch <branch>`. Like a snippet, the row is inserted and not run. The name is shell-quoted when it holds anything but letters, digits and `._/-`.
- New public surface in `features`: `GitStatus`, `git_status`, `git_switches`, `ItemKind::Branch`. No new dependency.

## D21. Tabs are a searchable list in a left sidebar (2026-12-21)
- The tab bar became a sidebar, 200 px wide and always shown, which replaces the bar of D17. The traffic lights sit at its top. Each row shows the label, the remote dot, and the branch pill of D20 under it. The active tab is the soft chip, × shows while the pointer is on the row, a press selects the tab and dragging a row reorders.
- Nothing clickable sits under the merged title bar (32 px, the old bar's height): AppKit may take a press there to move or zoom the window (not confirmed). The terminal and the list start below it.
- A search box over the list keeps the rows whose label or branch contains the text, ignoring case. Cmd+Shift+A (Chrome's key for tab search) or a click focuses it, Enter goes to the first match and clears it, Esc clears it.
- Double-click or Cmd+Shift+R opens a name box in the row, text selected. Enter, or a press on another row or a pane, keeps the name. Esc drops it. An empty name brings back the automatic title. The box remembers a shell of its tab, not the tab's index, so it stays with its tab when tabs move or close.
- Text boxes come before the terminal in the widget tree, and the terminal ignores a key that one of them captured, so typing in the search, rename or find box no longer reaches the shell. Esc is read with `event::listen_with`, because a focused text box captures it. A press focuses only the pane under the pointer.

## D22. Motion, icons and one table of actions (2026-12-23)
- **Motion** is 150 ms with an ease-out (BRIEF §5). `ui::Ease` is a number on its way to a target. After every message `App::settle` sends each of them to where it belongs, and nothing else starts a movement, so the code that opens, closes and reorders things does not know about them. The app asks for frames only while `App::moving` says so, and idle CPU stays at zero. Input is handled at once, a closed panel is gone at once, and the sidebar resizes the terminal once, not on every frame. `window.motion = false` or macOS Reduce Motion (read at launch) turns it off, and so do scripts, so their pictures do not depend on timing.
- **Scrolling** goes by pixels: a view is `display_offset` plus a part of a line (`Slot::up`). For that the core's `Snapshot` has `below`, the line under the view, empty when the view is not scrolled back, and `SnapshotCursor::row` is `rows.len()` when the cursor is on that line.
- **Icons** are a font of our own, `assets/fonts/icons.ttf` (14 KB), drawn by `scripts/icons.swift`. So there is no license to carry and no image or SVG support to add to iced (D7), and an icon takes a color and a size like any text. `ui::Icon` lists them in the script's order, and a test checks that both have the same number.
- **Colors** of the controls are mixed from the terminal theme (`ui::Paint`), so they fit a user's theme too. A test keeps the quiet labels at a contrast of 4.5 or more on the sidebar, the panels and the text boxes of both built-in themes.
- **Actions** are one table, `actions::GROUPS`: name, label, shortcuts, icon. The keys, the palette, the tooltips and the list on Cmd+/ read it, and a test keeps `docs/KEYBINDINGS.md` equal to it. Shortcuts from `config.toml` are not possible yet.
- **Keys** reach `ui::Watch` first, the top layer of the window. A focused iced text box types the letter of a Cmd chord and keeps Esc, so the `event::listen_with` of D21 is gone. `Watch` also keeps the repeats of a key it took: holding the Enter that picks a command in the palette must not run it in the shell.
- **Layers** of the window are a fixed list, some of them empty. iced finds a widget's state by its position, so a note that came up below an open palette would take the keyboard from it. For the same reason every row of the tab list is wrapped in the same widget: `keyed::Column` does not check the type and crashed.
- **The title bar** is ours. AppKit hands presses under a transparent title bar to the window's view (tried with a small AppKit window; D21 had left it open), so the sidebar button can sit there. It also means that AppKit does nothing with the rest of them: a press on the strip starts `performWindowDrag`, and a double-click zooms the window.
- **Closed tabs** can be reopened, the last 20 of them: the name, the folder or the ssh host, not the output.
- **UI tests** (`ui_tests.rs`) build the window's widgets without a window and send them key presses, clicks and drags. They use `iced_runtime`, already in the lock file through iced, as a dev-dependency. They need a GPU and pass without checking anything on a machine that has none.
