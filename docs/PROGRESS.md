# Progress

Read BRIEF.md first. This file says where work stands so a new session can pick up. Budgets table at the bottom. All numbers so far are x86_64 under Rosetta (DECISIONS D2).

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
- [x] 16 / 256 / truecolor; bold, italic, dim, underline (single, double, curly, dotted, dashed, colored), strikethrough, inverse, hidden
- [x] Cursor shapes (block, beam, underline, hollow when unfocused); resize with reflow; scrollback with trackpad scrolling; alternate screen
- [x] Box drawing and block elements drawn as rectangles (no gaps at line height 1.2)
- [x] Keys: xterm encoding, F1–F12, keypad mode, modifiers; mouse reporting (SGR/UTF-8/X10); focus reports; alternate scroll
- [x] vim, less, `git log`, `top` render and behave (scripted screenshots, 2026-12-18)
- [ ] tmux, htop, fzf: not installed on this machine, still to verify
- [x] Emoji and CJK widths (2 cells, centered, never shift the grid)
- [x] Option-as-Meta setting (default left Option; config wiring in M2)
- [x] Idle CPU ~0%; `--bench-startup`; `--screenshot <path> --script <file>` (+ `scroll` and `key` directives)
- [x] Budgets measured (below); startup over budget, profiling scheduled for M2
- [x] Fixed an `alacritty_terminal` crash with a scroll region while scrolled back (DECISIONS D8)

### M2 status (2026-12-18, paused at the usage limit)
- Done and merged: config types plus live reload (notify 8, one-line errors in a red bar, clamping, `MYTERM_CONFIG`); themes (tuned dark/light, `auto`, user theme files, palette shared for OSC queries); bundled JetBrains Mono; zoom (Cmd+=/-/0, script `action`); cursor style and blink; padding; `--focused`; startup 364 → ~200 ms (D10); `--bench-latency` (median 0.5 ms, max ≈ 1 frame).
- In progress: the fonts agent's branch `worktree-agent-a72eb37d8d16eb752`, stopped before reporting. Its worktree may hold uncommitted work: review it, finish or redo family fallback to Menlo (`terminal::font`), 1-physical-pixel strokes and Retina snapping, zoom without a wrong-size frame, Powerline glyphs, and draw/frame timings.
- Left for M2: live reload of theme files (watch `themes/`, D12 note); move `FONT_SIZES` into config; set workspace `rust-version` to iced's 1.88; re-measure all budgets on an idle machine; the M2 checkpoint (summary, budgets, ≤ 10 smoke tests; ask again about a native toolchain and tmux/htop/fzf).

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
| Launch to first prompt (warm) | ≤ 150 ms | M1: mean 364 ms, min 302 ms (`scripts/bench-startup.sh`, empty zsh config). Over budget. Clean `zsh -l -i` alone is 50 ms, the system-font scan 15 ms; the other ~250 ms are not profiled yet |
| Idle memory, 1 tab | ≤ 80 MB RSS | M1: 54 MB RSS, 41 MB footprint (`scripts/bench-memory.sh`) |
| Each extra tab | ≤ 10 MB | needs tabs (M4) |
| Idle CPU | ~0% | M1: 0.0% |
| Keypress to pixels | ≤ 1 frame | not measured yet |
| `cat` 100 MB file | responsive, ≤ 2× Alacritty | M1: 103 MB/s end to end, peak 83 MB RSS (`scripts/bench-throughput.sh`); parser alone 113–148 MB/s (criterion). Alacritty not installed, so no ratio yet |
