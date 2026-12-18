# Architecture

A native macOS terminal in Rust. One process, no web views. Follows BRIEF.md §4; any change needs an entry in `DECISIONS.md`.

## Workspace

| Directory | Package | Owns |
|---|---|---|
| `crates/core` | `myterm-core` | PTY spawn, reader and writer threads, OSC 133/7 scanner, `Terminal` (wraps `alacritty_terminal::Term`), `Snapshot`. No UI deps, no async runtime. |
| `crates/features` | `myterm-features` | Command index (SQLite), zsh history import, fuzzy finder (`nucleo`), snippets, SSH hosts, git status (`/usr/bin/git`). |
| `crates/app` | `myterm` (binary) | iced app: window, tabs, splits, rendering, input, clipboard, config, themes, palette UI. |
| `shell/zsh` | | ZDOTDIR shims and hooks (OSC 133 A/B/C/D, OSC 7). |
| `assets` | | Bundled font, icon, default themes. |
| `scripts` | | `check.sh` (review gate), bench scripts. |

Dependency direction: `app → features → core`, `app → core`. The public items in `crates/core/src/lib.rs` and `crates/features/src/lib.rs` are the cross-crate contract.

## Data flow

1. **Spawn.** `Pane::spawn` starts `/bin/zsh -l` in a PTY with `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=myterm`. With integration on, `ZDOTDIR` points to a temp folder of shims (`.zshenv`, `.zprofile`, `.zshrc`, `.zlogin`); each sources the user's real file and restores the original `ZDOTDIR`; the `.zshrc` shim adds our hooks. User dotfiles are never written.
2. **Hooks.** `add-zsh-hook` (never clobbers user hooks) emits OSC 133 A/B/C/D and OSC 7 (`file://host/path`). Must coexist with oh-my-zsh, Powerlevel10k and starship.
3. **Reader thread, one per pane.** Reads the PTY in 64 KB chunks, scans OSC 133/7 itself (`alacritty_terminal` ignores them), feeds the bytes into the shared `Terminal` behind a `FairMutex`, and calls the pane's `EventSink` with events plus **one coalesced `Wakeup`** (re-armed by `Pane::update_snapshot`).
4. **Writer thread, one per pane.** Keys, pastes and terminal replies (DA, DSR, color queries) go through a channel, so the UI never blocks on a full PTY.
5. **UI thread.** iced on wgpu (Metal). On `Wakeup`: `update_snapshot` (lock, copy only damaged visible rows, unlock), then draw. At most one redraw per frame; none while idle.
6. **Features.** The app forwards `PaneEvent::Shell` events to `CommandIndex::ingest`, which writes SQLite on its own thread. History import runs on a background thread after the first frame. Fuzzy matching runs on `nucleo` worker threads.

## Rules

- No async runtime in `core`: plain threads plus `crossbeam-channel`.
- Hold the terminal lock only long enough to copy rows (`Pane::with_terminal` closures stay short).
- Scrollback capped by config (default 10,000 lines).
- Only permissive dependency licenses, enforced by `cargo deny check` (`deny.toml`).
- `main` always builds and runs; `scripts/check.sh` is the merge gate.
