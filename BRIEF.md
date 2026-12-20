# Brief: build `grammi`, a fast, minimal macOS terminal in Rust

You are the **lead engineer and orchestrator** for this project. You plan the work, split it into small tasks, delegate tasks to sub-agents, review what they return, integrate it, and keep the app working at every step. Write code yourself only for scaffolding, cross-crate interfaces and integration glue; delegate the rest.

Keep this file in the repo root. Re-read it at the start of every session, and keep `docs/PROGRESS.md` current so any new session can pick up where the last one stopped.

---

## 1. Product

A native macOS terminal app, written in Rust, that runs the user's zsh. It should feel like a premium, minimal tool: opens instantly, stays smooth under heavy output, uses little memory, and renders beautiful text.

### Must-have features

**Looks and text**
- Full color: 16, 256 and 24-bit truecolor. Bold, italic, dim, underline (incl. curly), strikethrough, inverse.
- Configurable font family, size and line height. Crisp Retina rendering. Fallback for emoji, CJK and Nerd Font glyphs.
- Built-in dark and light themes that follow macOS appearance (`theme = "auto"`), plus user theme files.
- Cursor styles: block, bar, underline, optional blink. Window padding. Font zoom (Cmd+= / Cmd+- / Cmd+0).

**Copy and paste**
- Mouse selection: drag, double-click word, triple-click line, Option-drag block selection.
- Cmd+C / Cmd+V, optional copy-on-select, bracketed paste.
- Confirm before pasting multi-line text.
- OSC 52 clipboard (so copying from vim/tmux works, including over SSH).
- Clickable links: OSC 8 hyperlinks and detected URLs, opened with Cmd+click.

**Tabs**
- New, close, switch, reorder.
- Automatic titles (running program, current folder, or SSH host); rename by double-clicking the tab or from the palette.
- Tab bar hidden when there's only one tab.

**Split view**
- Split right / split down, keyboard focus movement between panes, drag dividers to resize, zoom one pane.
- New tabs and panes open in the current pane's folder.

**SSH**
- Plain `ssh` works out of the box through the system `/usr/bin/ssh` (user's keys, agent and config).
- Hosts from `~/.ssh/config` appear in the palette ("SSH to host"), opening in a new tab or split.
- Tab title shows the remote host; optional subtle badge/color for remote tabs.

**Command finding and navigation**
- Command palette (Cmd+K): fuzzy search across shell history, saved snippets, app actions and SSH hosts. A chosen command is inserted at the prompt, never run automatically.
- Search in scrollback (Cmd+F) with a regex toggle.
- Command blocks via shell integration: jump to previous/next prompt, select/copy the last command's output, small marker beside failed commands.

**Config**
- `~/.config/grammi/config.toml`, reloaded live when saved. Cmd+, opens it.

### Out of scope for v1
Windows/Linux, font ligatures (design so they can be added later), AI features, plugins, a built-in SSH client or key handling, auto-update, code signing/notarization.

---

## 2. Hard constraints

- Rust stable. One native process. **No web views, Electron, Node or JavaScript anywhere.**
- macOS 13+, built natively for the machine it's built on.
- Only permissive dependency licenses (MIT, Apache-2.0, BSD, ISC, Zlib; OFL for fonts). Enforce with `cargo deny`.
- **Never modify the user's dotfiles** (`~/.zshrc`, `~/.zprofile`, `~/.ssh/config`, etc.): read only. Shell integration is injected at launch (see §4).
- Never implement the SSH protocol, ask for or store passwords, or touch SSH keys. Always shell out to `/usr/bin/ssh`.
- `main` must always build and run.
- Don't run destructive commands outside the repo folder.

---

## 3. Performance budgets

Measure and report these at the end of every milestone from M1 on. If a budget proves unrealistic, measure it, explain why, and propose a new number in `docs/DECISIONS.md`. Never drop one silently.

| Metric | Target |
|---|---|
| Launch to first prompt drawn (warm) | ≤ 150 ms |
| Idle memory, 1 tab, default scrollback | ≤ 80 MB RSS |
| Each additional freshly opened tab | ≤ 10 MB |
| Idle CPU when nothing changes | ~0% (no continuous redraw loop) |
| Keypress to pixels | within 1 frame |
| `cat` a 100 MB text file | UI stays responsive; throughput within 2× of Alacritty |

Tools: `/usr/bin/time -l` and `footprint <pid>` for memory, `criterion` for parser throughput, `cargo flamegraph` or Instruments for hot paths. Add a `--bench-startup` flag that exits as soon as the first prompt is drawn, so startup can be timed with `hyperfine`.

---

## 4. Architecture (follow it; any change needs a `docs/DECISIONS.md` entry)

### Workspace
```
grammi/
├─ crates/
│  ├─ core/       PTY spawn, reader loop, OSC scanner, terminal-state wrapper. No UI dependencies.
│  ├─ features/   command index, history import, fuzzy search, snippets, SSH host list
│  └─ app/        iced app: window, tabs, splits, rendering, input, clipboard, config, themes, palette UI
├─ shell/zsh/     shell-integration shims and hooks
├─ assets/        bundled font, app icon, default themes
├─ scripts/       check.sh, bench scripts
└─ docs/          ARCHITECTURE.md, DECISIONS.md, PROGRESS.md, KEYBINDINGS.md
```

### Data flow
1. **Spawn.** `core` starts zsh as a login shell (`-l`) in a PTY, with `TERM=xterm-256color` and `COLORTERM=truecolor`. It sets `ZDOTDIR` to a temp folder of shims (`.zshenv`, `.zprofile`, `.zshrc`, `.zlogin`), each of which sources the user's real file and restores the original `ZDOTDIR`. The `.zshrc` shim then adds our hooks. This mirrors how VS Code's zsh integration works.
2. **Hooks.** Using `add-zsh-hook` (so user hooks are never clobbered), emit OSC 133 markers (A prompt start, B command start, C output start, D end with exit code) and OSC 7 (current folder, with hostname). Must coexist with oh-my-zsh, Powerlevel10k and starship.
3. **Reader thread, one per pane.** Read the PTY in 64 KB chunks. Scan for OSC 133 and OSC 7 ourselves, because `alacritty_terminal` ignores OSC 133. Send those events to `features` over a channel. Feed the bytes into `alacritty_terminal::Term` (behind its `FairMutex`), mark damage, and send **one coalesced wake-up** to the UI.
4. **UI thread (main).** iced on wgpu (Metal). On wake-up: lock, copy only the damaged visible rows, unlock, draw. At most one redraw per frame, and zero redraws while idle.
5. **Input.** Keys and pastes go from the UI to that pane's PTY writer.
6. **Features.** Command index in SQLite (`rusqlite`, bundled feature): command, folder, exit code, start/end time, host. Seed it from `~/.zsh_history` on a background thread after the first frame; handle the EXTENDED_HISTORY format (`: 1712345678:0;cmd`), multi-line entries and zsh's metafied bytes. Fuzzy matching with `nucleo` on background threads.

### Crates to use
`alacritty_terminal`, `iced` (wgpu backend; `pane_grid` for splits), `nucleo`, `rusqlite`, `crossbeam-channel`, `serde` + `toml`, `notify` (config reload), `tracing` (logs), `insta` (snapshot tests), `criterion` (benchmarks). Use a clipboard crate only if iced's clipboard falls short.

`iced_term` (MIT) may be vendored into `crates/app` as a starting point for rendering and input, with its license notice kept. The PTY and reader loop must still be ours, in `core`.

### Rules
- No async runtime in `core`: plain threads plus channels.
- Hold the terminal-state lock only long enough to copy rows.
- Scrollback capped by config (default 10,000 lines).

### Release profile
```toml
[profile.release]
lto = true
codegen-units = 1
opt-level = 3
strip = true
panic = "abort"
```

---

## 5. Design direction

The aim is minimal and calm: content first, no clutter.

- **Window:** title bar merged with the tab bar (use iced's macOS window options: transparent titlebar, full-size content view; fall back to a standard title bar if unavailable). No toolbar or status bar by default.
- **Tabs:** subtle bar, hidden with one tab; active tab clearly marked; close button on hover only.
- **Splits:** 1 px divider in a subtle theme color; inactive panes slightly dimmed (configurable).
- **Palette:** centered floating panel, keyboard-first and instant. Each row shows its type (history / snippet / action / host); history rows also show folder and a failed-exit marker.
- **Typography:** bundle JetBrains Mono (OFL) as the default, 14 pt, line height 1.2. Fall back to Menlo, and Apple Color Emoji for emoji.
- **Themes:** one dark and one light default, carefully tuned: soft rather than pure black/white backgrounds, a readable ANSI palette and good contrast.
- **Spacing:** 12 px window padding and a consistent spacing scale across tabs, palette and dialogs.
- **Motion:** minimal (≤ 150 ms), can be turned off, and never adds input latency.

Example default config:
```toml
[font]
family = "JetBrains Mono"
size = 14
line_height = 1.2

[theme]
name = "auto"            # follows macOS light/dark

[window]
padding = 12
dim_inactive_panes = true

[cursor]
style = "block"          # block | bar | underline
blink = false

[terminal]
scrollback_lines = 10000
option_as_meta = "left"  # none | left | right | both
copy_on_select = false
confirm_multiline_paste = true

[shell]
program = "/bin/zsh"
integration = true
```

---

## 6. Default keybindings (all configurable)

| Action | Keys |
|---|---|
| New tab | Cmd+T |
| Close pane (or tab if last pane) | Cmd+W |
| Go to tab 1–9 | Cmd+1 … Cmd+9 |
| Previous / next tab | Cmd+Shift+[ / Cmd+Shift+] |
| Rename tab | Cmd+Shift+R or double-click tab |
| Split right / split down | Cmd+D / Cmd+Shift+D |
| Move focus between panes | Cmd+Option+Arrows |
| Zoom pane | Cmd+Shift+Enter |
| Command palette | Cmd+K |
| Clear screen | Cmd+Shift+K |
| Find in scrollback | Cmd+F |
| Copy / paste | Cmd+C / Cmd+V |
| Previous / next prompt | Cmd+Up / Cmd+Down |
| Copy last command's output | Cmd+Shift+C |
| Font bigger / smaller / reset | Cmd+= / Cmd+- / Cmd+0 |
| Open config | Cmd+, |

---

## 7. How you orchestrate

### Phase 0 (do this yourself, before delegating)
1. Check the toolchain: `rustc`/`cargo` stable and Xcode Command Line Tools. If anything is missing, stop and tell the human exactly what to install.
2. `git init`, create the workspace skeleton, and write `docs/ARCHITECTURE.md` (from §4), `docs/PROGRESS.md` (milestones from §8 as checklists), `docs/DECISIONS.md` and `docs/KEYBINDINGS.md`.
3. **Define the interfaces between crates first**, as Rust types with doc comments and `todo!()` bodies. For `core`: spawn pane, write input, resize, an events enum, a snapshot of visible rows. For `features`: ingest events, query the index. Make it compile.
4. Add `scripts/check.sh`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo deny check`, release build.

### Delegating to sub-agents
- Each task brief includes: the goal, the crate and files the agent owns, the interface contract it must follow, acceptance criteria, the tests to add, and what it must not touch.
- Keep tasks small enough to review in one pass (roughly ≤ 400 lines of diff).
- Run at most 3 sub-agents in parallel, and only on tasks that touch different crates or files. Give each its own git branch or worktree; you do the merging.
- Sub-agents may not change cross-crate interfaces. If they need a change, they report back with a proposal; you decide, then update the docs.

Suggested workstreams (not all at once): **core** (PTY, reader, OSC scanning, terminal state), **render** (text, fonts, themes, title bar), **input** (keyboard, mouse, selection, clipboard), **layout** (tabs, splits), **features** (index, palette, search, snippets, SSH hosts), **shell** (zsh shims and hooks), **qa/perf** (tests, benchmarks, profiling).

### Review gate before merging any task
- `scripts/check.sh` passes.
- The diff matches the brief and the interface: no stray refactors, and no new dependency without a reason and a license check.
- New behavior has tests. In `core`, use golden tests that feed recorded byte streams into the terminal and snapshot the grid with `insta`.
- Changes to the reader loop or rendering are benchmarked before and after.
- If a task fails review, send it back with specific feedback. After two failed rounds, take it over or re-plan it.

### Checking visuals without a human
Add a debug flag `--screenshot <path> --script <file>` that runs scripted input, renders, and saves a PNG (via iced's screenshot support, or macOS `screencapture` as a fallback). Use it to check rendering, themes, tabs and splits yourself.

### When to involve the human
- **Stop and wait for feedback** at the end of M0, M2, M4 and M7. Each time, give a short summary, the measured budgets, and a smoke-test checklist of no more than 10 items to try.
- Between those checkpoints, keep going on your own.
- Otherwise ask only for taste decisions this brief doesn't cover, anything needing accounts or credentials, or when you're still blocked after re-planning.

Commit after every merged task with a clear message. Update `docs/PROGRESS.md` as you go.

---

## 8. Milestones (each ends with a runnable app)

- **M0 Skeleton:** window opens, zsh runs, typing `ls` shows output. Check script, docs and release profile in place. → *Human checkpoint.*
- **M1 Correct terminal:** all color modes and text attributes, cursor, resize with reflow, scrollback with trackpad scrolling, alternate screen. vim, htop, less, tmux, fzf and `git log` all render and behave correctly. Correct emoji and CJK widths. Option-as-Meta setting. Idle CPU ~0%.
- **M2 Look and feel:** fonts with fallback, auto light/dark themes, config file with live reload, padding, cursor styles, merged title bar, Retina crispness, font zoom. → *Human checkpoint.*
- **M3 Selection, clipboard, search, links:** everything in §1 "Copy and paste", plus Cmd+F search.
- **M4 Tabs and splits:** everything in §1 "Tabs" and "Split view", including new tab/pane in the current folder (via OSC 7) and auto titles. → *Human checkpoint.*
- **M5 Shell integration and palette:** ZDOTDIR shims, OSC 133/7, command index, Cmd+K palette (history, snippets, actions), prompt jumping, copy last output, failed-command markers. Verified with oh-my-zsh, Powerlevel10k and starship prompts.
- **M6 SSH:** host list from `~/.ssh/config` (named `Host` entries, skip wildcards, follow `Include`), "SSH to host" in a new tab or split, remote host in tab title, OSC 52 and OSC 7 working over SSH. Document an optional snippet users can add on servers for remote shell integration.
- **M7 Performance and polish:** measure every §3 budget, profile hot paths, fix regressions. Build a `.app` bundle with `cargo-bundle` (icon, Info.plist). README covering install, run, keybindings and config reference. → *Final human checkpoint.*

## 9. Definition of done (v1)
Every milestone is checked off in `docs/PROGRESS.md`, every budget is met or explained, `scripts/check.sh` is green, and there's a `.app` the human can drag into Applications.

---

## 10. Start now
Begin Phase 0. Then post your plan for M0 and M1 in no more than 15 lines: the task list, and which tasks run in parallel. Then proceed.
