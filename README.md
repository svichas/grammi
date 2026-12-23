# grammi

A fast, minimal macOS terminal written in Rust. It runs your zsh in a single native process with no web views. It's built on `alacritty_terminal` and `iced` (wgpu/Metal).

- Truecolor, all the usual text styles, crisp Retina text, emoji and CJK fallback
- Tabs in a searchable sidebar (Cmd+B hides it): drag to reorder, double-click to rename, and see which one finished, failed or rang the bell
- Split panes you can resize and zoom from the keyboard. New tabs and panes open in the current folder
- Command palette (Cmd+K) for shell history, snippets, app actions, SSH hosts and git branches
- A list of every shortcut on Cmd+/
- Smooth scrolling and short animations, which follow macOS Reduce Motion
- Search in scrollback, clickable links, OSC 52 clipboard, prompt-to-prompt jumps
- Auto light/dark theme, user themes, and a TOML config that reloads when you save it

See [docs/KEYBINDINGS.md](docs/KEYBINDINGS.md) for the shortcuts.

## Requirements

- macOS 13 or later
- Rust 1.88 or later. Install a native toolchain with [rustup](https://rustup.rs). On Apple Silicon, an x86_64 toolchain builds a binary that runs under Rosetta (see [DECISIONS D2](docs/DECISIONS.md)).
- For `scripts/check.sh`: `cargo install cargo-deny`
- For the benchmarks: `cargo install hyperfine`

## Install

Build the app bundle and copy it to Applications:

```bash
scripts/bundle.sh
```

```bash
cp -R target/release/grammi.app /Applications/
```

The bundle isn't signed or notarized. A copy built on your own Mac opens normally. If you copy it to another Mac, Gatekeeper blocks it the first time: right-click the app and choose Open.

## Configuration

Settings live in `~/.config/grammi/config.toml`. Press Cmd+, to open it. If the file doesn't exist yet, Cmd+, creates it with every setting commented ([assets/config.toml](assets/config.toml)). Changes apply as soon as you save. A bad value shows a note at the bottom of the window until you fix it.

Files beside `config.toml`:

| File | Purpose |
|---|---|
| `themes/<name>.toml` | User themes. Pick one with `[theme] name = "<name>"`. See [assets/themes/gruvbox-dark.toml](assets/themes/gruvbox-dark.toml) for an example. |
| `snippets` | One command per line. They show up in Cmd+K. |
| `commands.sqlite` | Command index, seeded from `~/.zsh_history`. Created by grammi. |

grammi never edits your dotfiles. Shell integration (prompt marks, current folder, command history) is added at launch through temporary `ZDOTDIR` shims. To get the same features over SSH, copy [shell/remote.zsh](shell/remote.zsh) to the server and source it at the end of that machine's `~/.zshrc`.

## Development

```bash
cargo run -p grammi
```

Useful environment variables:

| Variable | Effect |
|---|---|
| `GRAMMI_CONFIG=/path/config.toml` | Use this config instead of `~/.config/grammi/config.toml` |
| `GRAMMI_LOG=debug` | Log level or filter, in `tracing` `EnvFilter` syntax (default `warn`) |

Command-line flags, mostly for testing:

| Flag | Effect |
|---|---|
| `--screenshot <file.png>` | Render to a PNG and exit, without showing the window |
| `--script <file>` | Type input before the screenshot. The directives are listed in [crates/app/src/script.rs](crates/app/src/script.rs). |
| `--focused` | Draw as if the window is focused |
| `--bench-startup` / `--bench-latency` | Used by the bench scripts |

### Tests

```bash
cargo test --workspace
```

The terminal golden tests in `crates/core/tests` use [insta](https://insta.rs) snapshots. After an intended change, review the new snapshots with `cargo insta review` (needs `cargo install cargo-insta`), or accept them all:

```bash
INSTA_UPDATE=always cargo test -p grammi-core --test golden
```

The UI tests in [crates/app/src/ui_tests.rs](crates/app/src/ui_tests.rs) type, click and drag in the real widgets without opening a window.

### Before merging

[scripts/check.sh](scripts/check.sh) is the merge gate. It runs fmt, clippy with `-D warnings`, the tests, `cargo deny` (permissive licenses only) and a release build:

```bash
scripts/check.sh
```

### Benchmarks

Each script builds a release binary and runs zsh with an empty config, so your own shell setup doesn't skew the numbers. The budgets are in [BRIEF.md](BRIEF.md) §3, and the latest results are in [docs/PROGRESS.md](docs/PROGRESS.md).

| Script | Measures |
|---|---|
| `scripts/bench-startup.sh` | Launch to first prompt drawn (hyperfine) |
| `scripts/bench-latency.sh` | Keypress to pixels |
| `scripts/bench-memory.sh` | Idle RSS, footprint and CPU |
| `scripts/bench-throughput.sh` | `cat` of 100 MB, compared with Alacritty if it's installed |

The parser throughput benchmark uses criterion: `cargo bench -p grammi-core`.

## Building

```bash
cargo build --release
```

That builds `target/release/grammi`, a bare executable. If you open it from Finder, macOS starts it inside Terminal.app. `scripts/bundle.sh` wraps it in `target/release/grammi.app` so it opens as an app of its own. The release profile uses LTO, a single codegen unit and `panic = "abort"`.

## Layout

```
crates/core/      PTY, reader/writer threads, OSC 133/7 scanner, terminal state (no UI deps)
crates/features/  command index (SQLite), history import, fuzzy finder, snippets, SSH hosts, git status
crates/app/       the iced app: window, sidebar, splits, rendering, input, config, themes, palette
shell/zsh/        ZDOTDIR shims and hooks, embedded in the binary
assets/           bundled JetBrains Mono font, icon font, app icon, default config, example theme
scripts/          check.sh, bundle.sh, icon.swift, icons.swift, bench scripts
docs/             ARCHITECTURE, DECISIONS, PROGRESS, KEYBINDINGS
```

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the data flow and [docs/DECISIONS.md](docs/DECISIONS.md) for why things are the way they are.

## License

The bundled JetBrains Mono font is under the SIL Open Font License ([assets/fonts/OFL.txt](assets/fonts/OFL.txt)). Dependencies are limited to permissive licenses by [deny.toml](deny.toml).
