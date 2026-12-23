# Keyboard shortcuts

⌘/ shows this list in the app, and the palette (⌘K) runs every one of them by name. They are fixed for now: the table is `GROUPS` in `crates/app/src/actions.rs`, and a test keeps this page equal to it.

⌘ Command, ⇧ Shift, ⌥ Option, ⌃ Control, ⏎ Enter, ⎋ Esc, ⇥ Tab, ↖ Home (Fn+←), ↘ End (Fn+→).

## Tabs

| Action | Keys |
|---|---|
| Go to tab 1–9 | ⌘1 … ⌘9 |
| New tab | ⌘T |
| Close tab | ⇧⌘W |
| Reopen closed tab | ⇧⌘T |
| Next tab | ⌃⇥ or ⇧⌘] |
| Previous tab | ⌃⇧⇥ or ⇧⌘[ |
| Move tab up | ⇧⌘↑ |
| Move tab down | ⇧⌘↓ |
| Rename tab | ⇧⌘R |
| Search tabs | ⇧⌘A |

## Panes

| Action | Keys |
|---|---|
| Split right | ⌘D |
| Split down | ⇧⌘D |
| Close pane | ⌘W |
| Zoom pane | ⇧⌘⏎ |
| Next pane | ⌘] |
| Previous pane | ⌘[ |
| Focus pane left | ⌥⌘← |
| Focus pane right | ⌥⌘→ |
| Focus pane above | ⌥⌘↑ |
| Focus pane below | ⌥⌘↓ |
| Move divider left | ⌃⌘← |
| Move divider right | ⌃⌘→ |
| Move divider up | ⌃⌘↑ |
| Move divider down | ⌃⌘↓ |
| Make panes equal | ⌃⌘= |

## Terminal

| Action | Keys |
|---|---|
| Command palette | ⌘K or ⇧⌘P |
| Find | ⌘F |
| Find next | ⌘G |
| Find previous | ⇧⌘G |
| Copy | ⌘C |
| Paste | ⌘V |
| Select all | ⌘A |
| Copy last output | ⇧⌘C |
| Previous prompt | ⌘↑ |
| Next prompt | ⌘↓ |
| Scroll to top | ⌘↖ |
| Scroll to bottom | ⌘↘ |
| Clear screen | ⇧⌘K |

## View

| Action | Keys |
|---|---|
| Show or hide tabs | ⌘B |
| Bigger text | ⌘= or ⇧⌘= or ⌘+ |
| Smaller text | ⌘- |
| Reset text size | ⌘0 |
| Full screen | ⌃⌘F |
| Minimize | ⌘M |
| Settings | ⌘, |
| Keyboard shortcuts | ⌘/ |

## In a panel

| Where | Keys |
|---|---|
| Palette | ↑ ↓, ⌃P ⌃N or the wheel move, ⏎ picks, ⇧⏎ opens a host in a split, ⎋ or a click outside closes |
| Find | ⏎ or ⌘G goes to the next match, ⇧⏎ or ⇧⌘G to the previous one, ⎋ closes |
| Paste question | ⏎ pastes, ⎋ cancels |
| Tab search | ⏎ goes to the first match, ⎋ clears |
| Tab name | ⏎ or a click elsewhere keeps it, ⎋ drops it, an empty name brings back the automatic one |

⌘W closes the palette, the paste question or this list if one is open, and leaves the pane behind it alone.

## With the mouse

| On | Does |
|---|---|
| A tab | A click selects it, a drag moves it, a double-click renames it, a middle-click closes it |
| The title bar | A drag moves the window, a double-click zooms it |
| The line between two panes | A drag resizes them |

## In the terminal

Shift+PageUp and Shift+PageDown scroll by a page. Left Option acts as Meta (sends Esc and the key) by default; right Option types macOS characters. The setting is `terminal.option_as_meta` (`none`, `left`, `right`, `both`).
