//! Every command the app has, in one table: its name in scripts, its label, icon and keys.
//! The key handler, the palette, the tooltips and the ⌘/ sheet all read this table, so a
//! shortcut that is shown is a shortcut that works.

use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{Key, Modifiers};
use iced::widget::pane_grid::Direction;

use crate::ui::Icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    /// Bring back the last closed tab: its folder, or its host, and its name.
    ReopenTab,
    CloseTab,
    /// Tab 1–9.
    Tab(u8),
    TabPrev,
    TabNext,
    TabUp,
    TabDown,
    Rename,
    /// Put the keyboard in the search box over the tab list.
    SearchTabs,
    SplitRight,
    SplitDown,
    /// Close the focused pane, and its tab when it is the only one.
    Close,
    /// Zoom the focused pane, or restore it.
    ZoomPane,
    PanePrev,
    PaneNext,
    Focus(Direction),
    /// Move the divider beside the focused pane.
    Resize(Direction),
    EvenPanes,
    /// Open or close the command palette.
    Palette,
    Find,
    FindPrev,
    FindNext,
    Copy,
    Paste,
    SelectAll,
    /// Copy the last command's output.
    CopyOutput,
    PromptPrev,
    PromptNext,
    Top,
    Bottom,
    /// Empty the screen and the scrollback.
    Clear,
    /// Show or hide the tab list.
    Sidebar,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FullScreen,
    Minimize,
    OpenConfig,
    /// Show or hide the list of shortcuts.
    Shortcuts,
}

pub struct Entry {
    pub action: Action,
    /// What `action <name>` in a script calls it.
    pub name: &'static str,
    pub label: &'static str,
    /// The chords that run it, written as in macOS menus. The first is the one shown.
    pub keys: &'static [&'static str],
    pub icon: Icon,
}

const fn entry(
    action: Action,
    name: &'static str,
    label: &'static str,
    keys: &'static [&'static str],
    icon: Icon,
) -> Entry {
    Entry {
        action,
        name,
        label,
        keys,
        icon,
    }
}

/// The table, in the groups the shortcut sheet shows. [`Action::Tab`] has no row: ⌘1–⌘9 are
/// matched as a range.
#[rustfmt::skip]
pub const GROUPS: [(&str, &[Entry]); 4] = [
    ("Tabs", &[
        entry(Action::NewTab, "new_tab", "New tab", &["⌘T"], Icon::Plus),
        entry(Action::CloseTab, "close_tab", "Close tab", &["⇧⌘W"], Icon::Close),
        entry(Action::ReopenTab, "reopen_tab", "Reopen closed tab", &["⇧⌘T"], Icon::Undo),
        entry(Action::TabNext, "tab_next", "Next tab", &["⌃⇥", "⇧⌘]"], Icon::Down),
        entry(Action::TabPrev, "tab_prev", "Previous tab", &["⌃⇧⇥", "⇧⌘["], Icon::Up),
        entry(Action::TabUp, "tab_up", "Move tab up", &["⇧⌘↑"], Icon::Up),
        entry(Action::TabDown, "tab_down", "Move tab down", &["⇧⌘↓"], Icon::Down),
        entry(Action::Rename, "rename", "Rename tab", &["⇧⌘R"], Icon::Pencil),
        entry(Action::SearchTabs, "search_tabs", "Search tabs", &["⇧⌘A"], Icon::Search),
    ]),
    ("Panes", &[
        entry(Action::SplitRight, "split_right", "Split right", &["⌘D"], Icon::SplitRight),
        entry(Action::SplitDown, "split_down", "Split down", &["⇧⌘D"], Icon::SplitDown),
        entry(Action::Close, "close", "Close pane", &["⌘W"], Icon::Close),
        entry(Action::ZoomPane, "zoom_pane", "Zoom pane", &["⇧⌘⏎"], Icon::Zoom),
        entry(Action::PaneNext, "pane_next", "Next pane", &["⌘]"], Icon::Panes),
        entry(Action::PanePrev, "pane_prev", "Previous pane", &["⌘["], Icon::Panes),
        entry(Action::Focus(Direction::Left), "focus_left", "Focus pane left", &["⌥⌘←"], Icon::Panes),
        entry(Action::Focus(Direction::Right), "focus_right", "Focus pane right", &["⌥⌘→"], Icon::Panes),
        entry(Action::Focus(Direction::Up), "focus_up", "Focus pane above", &["⌥⌘↑"], Icon::Panes),
        entry(Action::Focus(Direction::Down), "focus_down", "Focus pane below", &["⌥⌘↓"], Icon::Panes),
        entry(Action::Resize(Direction::Left), "resize_left", "Move divider left", &["⌃⌘←"], Icon::SplitRight),
        entry(Action::Resize(Direction::Right), "resize_right", "Move divider right", &["⌃⌘→"], Icon::SplitRight),
        entry(Action::Resize(Direction::Up), "resize_up", "Move divider up", &["⌃⌘↑"], Icon::SplitDown),
        entry(Action::Resize(Direction::Down), "resize_down", "Move divider down", &["⌃⌘↓"], Icon::SplitDown),
        entry(Action::EvenPanes, "even_panes", "Make panes equal", &["⌃⌘="], Icon::Panes),
    ]),
    ("Terminal", &[
        entry(Action::Palette, "palette", "Command palette", &["⌘K", "⇧⌘P"], Icon::Bolt),
        entry(Action::Find, "find", "Find", &["⌘F"], Icon::Search),
        entry(Action::FindNext, "find_next", "Find next", &["⌘G"], Icon::Down),
        entry(Action::FindPrev, "find_prev", "Find previous", &["⇧⌘G"], Icon::Up),
        entry(Action::Copy, "copy", "Copy", &["⌘C"], Icon::Copy),
        entry(Action::Paste, "paste", "Paste", &["⌘V"], Icon::Clipboard),
        entry(Action::SelectAll, "select_all", "Select all", &["⌘A"], Icon::Select),
        entry(Action::CopyOutput, "copy_output", "Copy last output", &["⇧⌘C"], Icon::Copy),
        entry(Action::PromptPrev, "prompt_prev", "Previous prompt", &["⌘↑"], Icon::Up),
        entry(Action::PromptNext, "prompt_next", "Next prompt", &["⌘↓"], Icon::Down),
        entry(Action::Top, "top", "Scroll to top", &["⌘↖"], Icon::Up),
        entry(Action::Bottom, "bottom", "Scroll to bottom", &["⌘↘"], Icon::Down),
        entry(Action::Clear, "clear", "Clear screen", &["⇧⌘K"], Icon::Clear),
    ]),
    ("View", &[
        entry(Action::Sidebar, "sidebar", "Show or hide tabs", &["⌘B"], Icon::Sidebar),
        entry(Action::ZoomIn, "zoom_in", "Bigger text", &["⌘=", "⇧⌘=", "⌘+"], Icon::Text),
        entry(Action::ZoomOut, "zoom_out", "Smaller text", &["⌘-"], Icon::Text),
        entry(Action::ZoomReset, "zoom_reset", "Reset text size", &["⌘0"], Icon::Text),
        entry(Action::FullScreen, "full_screen", "Full screen", &["⌃⌘F"], Icon::Screen),
        entry(Action::Minimize, "minimize", "Minimize", &["⌘M"], Icon::Down),
        entry(Action::OpenConfig, "open_config", "Settings", &["⌘,"], Icon::Sliders),
        entry(Action::Shortcuts, "shortcuts", "Keyboard shortcuts", &["⌘/"], Icon::Keyboard),
    ]),
];

pub fn all() -> impl Iterator<Item = &'static Entry> {
    GROUPS.iter().flat_map(|(_, entries)| entries.iter())
}

impl Action {
    pub fn from_name(name: &str) -> Option<Action> {
        let entry = all().find(|entry| entry.name == name)?;
        Some(entry.action)
    }

    /// Its row in the table. Only [`Action::Tab`] has none.
    pub fn entry(self) -> Option<&'static Entry> {
        all().find(|entry| entry.action == self)
    }

    /// Holding the keys down runs it again and again. Not for what opens or closes something:
    /// that is one per press.
    pub fn repeats(self) -> bool {
        use Action::*;
        matches!(
            self,
            TabNext | TabPrev | TabUp | TabDown | PaneNext | PanePrev | Focus(_) | Resize(_)
        ) || matches!(
            self,
            FindNext | FindPrev | PromptNext | PromptPrev | ZoomIn | ZoomOut
        )
    }

    /// What a focused text box does itself, so it gets the chord first.
    pub fn edits(self) -> bool {
        matches!(self, Action::Copy | Action::Paste | Action::SelectAll)
    }
}

/// The action a key press runs.
pub fn pressed(key: &Key, physical: Physical, mods: Modifiers) -> Option<Action> {
    // Anything without ⌘ or ⌃ is typing.
    if !mods.logo() && !mods.control() {
        return None;
    }
    let chord = chord(key, physical, mods)?;
    if let Some(n) = chord.strip_prefix('⌘').and_then(|key| key.parse().ok())
        && (1..=9).contains(&n)
    {
        return Some(Action::Tab(n));
    }
    let entry = all().find(|entry| entry.keys.contains(&chord.as_str()))?;
    Some(entry.action)
}

/// A key press as [`Entry::keys`] writes it: the modifiers in Apple's order, then the key.
fn chord(key: &Key, physical: Physical, mods: Modifiers) -> Option<String> {
    let held = [
        (mods.control(), '⌃'),
        (mods.alt(), '⌥'),
        (mods.shift(), '⇧'),
        (mods.logo(), '⌘'),
    ];
    let mut chord: String = held.iter().filter(|(on, _)| *on).map(|(_, c)| c).collect();
    match key {
        Key::Named(named) => chord.push(match named {
            Named::ArrowLeft => '←',
            Named::ArrowRight => '→',
            Named::ArrowUp => '↑',
            Named::ArrowDown => '↓',
            Named::Home => '↖',
            Named::End => '↘',
            Named::Enter => '⏎',
            Named::Tab => '⇥',
            _ => return None,
        }),
        // The Latin letter at that place on a Greek or Cyrillic layout, as macOS menus do.
        _ => chord.extend(key.to_latin(physical)?.to_uppercase()),
    }
    Some(chord)
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::Code;

    use super::*;

    const CMD: Modifiers = Modifiers::LOGO;

    fn press(key: &str, mods: Modifiers) -> Option<Action> {
        pressed(&Key::Character(key.into()), Physical::Code(Code::F35), mods)
    }

    #[test]
    fn chords_find_their_action() {
        assert_eq!(press("t", CMD), Some(Action::NewTab));
        assert_eq!(press("t", CMD | Modifiers::SHIFT), Some(Action::ReopenTab));
        assert_eq!(press("[", CMD), Some(Action::PanePrev));
        assert_eq!(press("=", CMD | Modifiers::SHIFT), Some(Action::ZoomIn));
        assert_eq!(press("9", CMD), Some(Action::Tab(9)));
        assert_eq!(press("0", CMD), Some(Action::ZoomReset));
        let named = |key, mods| pressed(&Key::Named(key), Physical::Code(Code::F35), mods);
        assert_eq!(named(Named::Tab, Modifiers::CTRL), Some(Action::TabNext));
        assert_eq!(
            named(Named::ArrowUp, CMD | Modifiers::ALT),
            Some(Action::Focus(Direction::Up))
        );
        // Typing, and what programs use, stays with the shell.
        assert_eq!(press("t", Modifiers::SHIFT), None);
        assert_eq!(press("c", Modifiers::CTRL), None);
        assert_eq!(named(Named::Enter, Modifiers::empty()), None);
    }

    #[test]
    fn chords_work_on_a_greek_layout() {
        let tau = Key::Character("τ".into());
        let place = Physical::Code(Code::KeyT);
        assert_eq!(pressed(&tau, place, CMD), Some(Action::NewTab));
    }

    #[test]
    fn names_and_chords_are_used_once() {
        let mut seen: Vec<&str> = Vec::new();
        for entry in all() {
            assert_eq!(Action::from_name(entry.name), Some(entry.action));
            assert_eq!(entry.action.entry().unwrap().name, entry.name);
            for word in entry.keys.iter().chain([&entry.name, &entry.label]) {
                assert!(!seen.contains(word), "{word} is in the table twice");
                seen.push(word);
            }
        }
    }

    #[test]
    fn the_docs_list_every_shortcut() {
        let docs = include_str!("../../../docs/KEYBINDINGS.md");
        for entry in all() {
            let row = format!("| {} | {} |", entry.label, entry.keys.join(" or "));
            assert!(docs.contains(&row), "docs/KEYBINDINGS.md has no row {row}");
        }
    }
}
