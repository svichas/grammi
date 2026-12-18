# Progress

Read BRIEF.md first. This file says where work stands so a new session can pick up. Budgets table at the bottom.

## Phase 0: setup
- [x] Toolchain checked (see DECISIONS D2: x86_64 Rust under Rosetta until a native toolchain is installed)
- [x] Git repo, workspace skeleton, release profile
- [x] Docs: ARCHITECTURE, DECISIONS, PROGRESS, KEYBINDINGS
- [x] Cross-crate interfaces (`core`, `features`) compile with `todo!()` bodies
- [x] `scripts/check.sh` and `deny.toml`

## M0 Skeleton (human checkpoint)
- [x] core: PTY spawn (`zsh -l`), reader + writer threads, `Terminal`, snapshot, golden test harness (12 golden + 4 PTY tests)
- [x] app: iced window (merged title bar), terminal widget, keyboard input, resize, wake-up subscription, `--screenshot/--script`, `--bench-startup`
- [x] Window opens, zsh runs, typing `ls` shows output (verified by scripted screenshot, 2026-12-18)

## M1 Correct terminal
- [ ] 16 / 256 / truecolor; bold, italic, dim, underline (incl. curly), strikethrough, inverse
- [ ] Cursor; resize with reflow; scrollback with trackpad scrolling; alternate screen
- [ ] vim, htop, less, tmux, fzf, `git log` render and behave
- [ ] Emoji and CJK widths
- [ ] Option-as-Meta setting
- [ ] Idle CPU ~0%; `--bench-startup`; `--screenshot <path> --script <file>`
- [ ] Budgets measured

## M2 Look and feel (human checkpoint)
- [ ] Fonts with fallback (JetBrains Mono bundled, Menlo, Apple Color Emoji)
- [ ] Auto light/dark themes, user theme files
- [ ] Config file with live reload; Cmd+, opens it
- [ ] Padding, cursor styles + blink, merged title bar, Retina crispness, font zoom

## M3 Selection, clipboard, search, links
- [ ] Drag, double-click word, triple-click line, Option-drag block selection
- [ ] Cmd+C / Cmd+V, copy-on-select, bracketed paste, multi-line paste confirm
- [ ] OSC 52 clipboard
- [ ] OSC 8 hyperlinks and detected URLs, Cmd+click
- [ ] Cmd+F search with regex toggle

## M4 Tabs and splits (human checkpoint)
- [ ] Tabs: new, close, switch, reorder; hidden with one tab; close on hover
- [ ] Auto titles (program, folder, SSH host); rename
- [ ] Splits: right/down, focus movement, drag to resize, zoom; dim inactive panes
- [ ] New tab/pane opens in the current pane's folder (OSC 7)

## M5 Shell integration and palette
- [ ] ZDOTDIR shims, OSC 133/7 hooks (oh-my-zsh, Powerlevel10k, starship)
- [ ] Command index (SQLite) + zsh history import
- [ ] Cmd+K palette: history, snippets, actions (inserts, never runs)
- [ ] Prompt jumping, copy last output, failed-command markers

## M6 SSH
- [ ] Hosts from `~/.ssh/config` (named, no wildcards, follows Include)
- [ ] "SSH to host" in new tab or split; remote host in tab title; remote badge
- [ ] OSC 52 and OSC 7 over SSH; documented remote integration snippet

## M7 Performance and polish (human checkpoint)
- [ ] Every budget measured; hot paths profiled
- [ ] `.app` bundle with `cargo-bundle` (icon, Info.plist)
- [ ] README: install, run, keybindings, config reference

## Budgets

| Metric | Target | Latest |
|---|---|---|
| Launch to first prompt (warm) | ≤ 150 ms | M0, indicative: 306 ms to first shell output (x86_64 under Rosetta; the user's own `zsh -l -i` takes 3.1 s, so M1 measures against a clean shell config) |
| Idle memory, 1 tab | ≤ 80 MB RSS | M0, indicative: 56 MB RSS, 41 MB footprint (x86_64) |
| Each extra tab | ≤ 10 MB | not measured |
| Idle CPU | ~0% | M0: 0.0%, 0 idle wakeups |
| Keypress to pixels | ≤ 1 frame | not measured |
| `cat` 100 MB file | responsive, ≤ 2× Alacritty | not measured |
