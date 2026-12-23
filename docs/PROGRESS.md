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

### M2 status (2026-12-18)
- Done: config plus live reload; themes (`auto`, user files, and saving a file in `themes/` reloads it, D14); bundled JetBrains Mono with Menlo when the configured family is missing, Apple Color Emoji via cosmic-text (D13); 1-physical-pixel strokes, snapped row height, Powerline arrows; zoom remeasures before the paint; cursor, blink, padding, `--focused`. `FONT_SIZES` lives in `config`. Workspace `rust-version` is 1.88 (D15).
- The fonts agent's worktree was reviewed and its renderer ported. Nothing was merged from that branch; the worktree can be deleted.
- `--bench-startup`, `--bench-latency`, `--screenshot` and `--script` keep the window hidden. A normal launch still shows it.
- Draw CPU (`grammi::render`, building quads and text, not the GPU): about 0.3 ms for a full screen of text, on x86_64 under Rosetta.
- Budgets were re-run, but the machine was busy (load ~11), so they do not replace an idle measurement. See the table. Still to ask: a native arm64 toolchain (D2), and installing tmux, htop and fzf for the M1 checks.

## M2 Look and feel (human checkpoint)
- [x] Fonts with fallback (JetBrains Mono bundled, Menlo, Apple Color Emoji)
- [x] Auto light/dark themes, user theme files
- [x] Config file with live reload; Cmd+, opens it
- [x] Padding, cursor styles + blink, merged title bar, Retina crispness, font zoom

Waiting on the human. Smoke tests, at most 10:

1. Launch `grammi`. The prompt is JetBrains Mono, and the theme follows macOS light/dark.
2. Run `ls`, then `vim` and `less`. Quit both.
3. Cmd+=, Cmd+-, Cmd+0. The grid stays aligned after each zoom.
4. In the config, set `font.family` to a name that is not installed and save. Text switches to Menlo.
5. `printf '──│┌┐  😀 中\n'`. Lines meet, the arrows fill their cells, emoji and 中 stay two cells wide.
6. Save `config.toml` with a bad line. One red error line. Fix it and the bar goes away.
7. With `theme.name` set to a file in `themes/`, edit that file and save. Colors update without restarting.
8. Cmd+, opens the config.
9. Set `cursor.style` and `cursor.blink` and save. The cursor follows.
10. Leave it idle. Activity Monitor should show about 0% CPU.

## M3 Selection, clipboard, search, links
- [x] Drag, double-click word, triple-click line, Option-drag block selection
- [x] Cmd+C / Cmd+V, copy-on-select, bracketed paste, multi-line paste confirm
- [x] OSC 52 clipboard (copy only, D16)
- [x] OSC 8 hyperlinks and detected URLs, Cmd+click
- [x] Cmd+F search with regex toggle

## M4 Tabs and splits (human checkpoint)
- [x] Tabs: new, close, switch, reorder; bar always visible; close on hover
- [x] Auto titles (program title, folder, remote host); rename
- [x] Splits: right/down, focus movement, drag to resize, zoom; dim inactive panes
- [x] New tab/pane opens in the current pane's folder once OSC 7 arrives (D17). zsh does not send it until M5

Waiting on the human. Smoke tests, at most 10:

1. Cmd+T opens a second tab. The bar is hidden again after you close back to one.
2. Cmd+1 and Cmd+2 switch tabs. Cmd+Shift+[ and Cmd+Shift+] cycle.
3. Drag a tab onto the other. They swap.
4. Hover a tab. × closes that tab.
5. Cmd+D splits right. Cmd+Shift+D splits down. Drag the divider.
6. Click a pane to focus it. The other one dims. Cmd+Option+arrows move focus.
7. Cmd+Shift+Enter zooms the focused pane, and again restores the split.
8. Cmd+W closes the focused pane, or the tab when it is the last pane.
9. Cmd+Shift+R renames the tab. Double-click does the same.
10. `printf '\e]7;file://localhost/tmp\a'`. A new tab started after that opens in `/tmp`.

## M5 Shell integration and palette
- [x] ZDOTDIR shims, OSC 133/7 hooks (oh-my-zsh, Powerlevel10k, starship)
- [x] Command index (SQLite) + zsh history import
- [x] Cmd+K palette: history, snippets, actions (inserts, never runs)
- [x] Prompt jumping, copy last output, failed-command markers

The hooks are prepended so they see the real exit code, and they wrap `zle-line-init` instead of replacing it (D18). A PTY test starts zsh with an empty home and checks OSC 133 A and OSC 7. oh-my-zsh, Powerlevel10k and starship are not installed here, so that coexistence is by construction (hooks are added, not overwritten) and still needs a machine that has them. The index opens after the first frame. Snippets are a `snippets` file next to `config.toml`.

Smoke tests, at most 10:

1. `pwd`, then Cmd+T. The new tab starts in that directory.
2. Run `true`, then `false`. A thin red mark sits on the `false` line.
3. Cmd+Up jumps to the previous prompt. Cmd+Down comes back.
4. Cmd+Shift+C copies the output of the last command, not the command itself.
5. Cmd+K. Type part of an old command. Enter inserts it and does not run it.
6. In the palette, choose "New tab". A tab opens; the command is not typed.
7. Put `echo snippets` in `~/.config/grammi/snippets` and open Cmd+K again. It is listed as a snippet.
8. A prompt that uses oh-my-zsh, Powerlevel10k or starship still draws, and the mark from step 2 still appears.

## M6 SSH
- [x] Hosts from `~/.ssh/config` (named, no wildcards, follows Include)
- [x] "SSH to host" in new tab or split; remote host in tab title; remote badge
- [x] OSC 52 and OSC 7 over SSH; documented remote integration snippet

`/usr/bin/ssh` is the whole client (D19). Enter on a host opens a tab; Shift+Enter splits right. The tab gets a dot and the host name immediately. OSC 52 already rides the PTY. Prompt marks and the remote directory need `shell/remote.zsh` on the server.

Smoke tests, at most 10:

1. Cmd+K, type a name from `~/.ssh/config`. The row says "SSH to" that name.
2. Enter. A new tab opens and its title is the host, with a dot beside it. `ssh` is asking for the connection, not a typed command.
3. Close it. Cmd+K, same host, Shift+Enter. The pane splits to the right instead of a new tab.
4. A `Host *` line does not appear. A host pulled in by `Include` does.
5. On a server, source `shell/remote.zsh` from `~/.zshrc`. A new local tab after `cd` there opens in that directory, and a failed command shows the mark.
6. From vim on that server, copy a line. It lands on the macOS clipboard.

## Git (added on request, 2026-12-18)
- [x] Branch, `*` for changes and `↑n ↓n` in a pill beside the tab's label, green when clean and yellow with changes (D20)
- [x] The same pill at the right end of the line being typed, hidden when text reaches it (D20)
- [x] Cmd+K lists the other local branches as `git switch <branch>` (inserted, not run)

Needs shell integration (OSC 7), so nothing shows with `shell.integration = false` or in a remote pane.

Smoke tests:

1. `cd` into a repository. The branch appears in green beside the tab's label. `cd ~` and it goes.
2. `touch x`. The branch turns yellow and gains `*`. `rm x` and it is gone at the next prompt.
3. `git switch -c try`. The label follows.
4. At a prompt in a repository, the pill is also at the right end of that line. Run `sleep 3` and it is gone until the next prompt.
5. Cmd+K, type part of another branch's name, Enter. `git switch <branch>` is typed and not run.

## UI refresh (added on request, 2026-12-23)
- [x] Motion: the sidebar, tabs, panels, the dimming of panes and scrolling ease in 150 ms; `window.motion` and macOS Reduce Motion turn it off (D22)
- [x] Icons: our own icon font, in the title bar, the sidebar, the palette and the panels (D22)
- [x] Shortcuts for every command, on Cmd+/, in the palette and in tooltips ([KEYBINDINGS](KEYBINDINGS.md))
- [x] Tabs: hide the sidebar, drag to reorder, reopen a closed one, and see which one is running, finished, failed or rang the bell
- [x] Panes: move and even out the dividers from the keyboard, cycle through them, true dimming
- [x] Palette with icons, matched letters and what Enter will do; a preview before a multi-line paste; errors as a note that can be put away
- [x] UI tests that type, click and drag without a window

The release before and after this, run in turns on 2026-12-23: launch 268 and 260 ms, keypress to frame 8.5 and 8.1 ms (medians), idle memory 48 MB and CPU 0.0% for both, `cat` 90 and 92 MB/s. The display was asleep, so read them as "no slower" and not as new numbers for the budgets below.

None of these steps was tried in the real window yet. Steps 5 and 9 need it most; most of the others have a UI test. They replace the steps about the tab bar in M4. Smoke tests:

1. Cmd+B hides the tabs and brings them back. The text moves once and the shell keeps its prompt.
2. Open four tabs and drag one up and down. The others make room, and it lands where you let go.
3. Run `sleep 3; false` and switch to another tab. The first one shows dots, then a red sign until you go back.
4. Cmd+Shift+W, then Cmd+Shift+T. The tab is back, with its name and folder.
5. Scroll with the trackpad, then with Shift+PageUp. Both are smooth, and typing goes back to the prompt at once.
6. Cmd+K, type part of an old command and hold Enter. It is inserted once and not run.
7. Cmd+/ lists every shortcut. Esc closes it.
8. Copy two lines and press Cmd+V. The question shows both. Esc cancels, Enter pastes.
9. Drag the window by its title bar, with the tabs shown and hidden. Double-click it to zoom the window, and again to go back.
10. Set `motion = false` in the config and save. Everything still works, without the movement.

## M7 Performance and polish (human checkpoint)
- [ ] Every budget measured; hot paths profiled
- [x] `.app` bundle: `scripts/bundle.sh` builds `target/release/grammi.app` with its Info.plist and icon, so it opens without a Terminal window (a script, not `cargo-bundle`: nothing to install). The icon is `assets/icon.svg`, rendered to `.icns` by `scripts/icon.swift` and `iconutil`
- [ ] README: install, run, keybindings, config reference

## Budgets

| Metric | Target | Latest |
|---|---|---|
| Launch to first prompt (warm) | ≤ 150 ms | Over budget. D10, machine under load: mean ~200 ms. Re-run 2026-12-18 while load was ~11: mean 448 ms, min 278 ms. Idle remeasure still open. The rest is winit plus wgpu under Rosetta (D2, D10) |
| Idle memory, 1 tab | ≤ 80 MB RSS | 58 MB RSS, 42 MB footprint (`scripts/bench-memory.sh`, 2026-12-18). Within budget |
| Each extra tab | ≤ 10 MB | needs tabs (M4) |
| Idle CPU | ~0% | 0.0% (same run) |
| Keypress to pixels | ≤ 1 frame | D10: median 0.5 ms. Re-run on the busy machine: median 1.5–1.7 ms, max 12–32 ms. Median is inside one frame; the max is not, and the machine was not idle |
| `cat` 100 MB file | responsive, ≤ 2× Alacritty | 102 MB/s, then 208 MB/s on the next pass (`scripts/bench-throughput.sh`). Both on the busy machine. Alacritty is not installed, so no ratio yet |
