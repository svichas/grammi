//! Tabs and the split of each tab. The shells live elsewhere, keyed by the `u64`
//! this stores in the grid.

use iced::widget::pane_grid::{self, Axis, Direction, Pane};

pub struct Desk {
    pub tabs: Vec<Tab>,
    pub current: usize,
}

pub struct Tab {
    pub grid: pane_grid::State<u64>,
    pub focus: Pane,
    /// A name the user typed. `None` means the automatic title.
    pub name: Option<String>,
}

/// What [`Desk::close`] or [`Desk::close_tab`] removed.
pub enum Closed {
    /// The panes of these shells. Another tab is still open.
    Shells(Vec<u64>),
    /// It was the last tab. The desk keeps it, so the window can still draw until the app exits.
    Last,
}

impl Desk {
    pub fn new(id: u64) -> Self {
        let (grid, focus) = pane_grid::State::new(id);
        Self {
            tabs: vec![Tab {
                grid,
                focus,
                name: None,
            }],
            current: 0,
        }
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.current]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.current]
    }

    pub fn focused_id(&self) -> u64 {
        let tab = self.tab();
        *tab.grid.get(tab.focus).expect("focused pane")
    }

    /// The tab that holds shell `id`.
    pub fn tab_of(&self, id: u64) -> Option<usize> {
        let holds = |tab: &Tab| tab.grid.iter().any(|(_, shell)| *shell == id);
        self.tabs.iter().position(holds)
    }

    pub fn new_tab(&mut self, id: u64) {
        let (grid, focus) = pane_grid::State::new(id);
        self.tabs.push(Tab {
            grid,
            focus,
            name: None,
        });
        self.current = self.tabs.len() - 1;
    }

    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.current = index;
        }
    }

    /// `step` is -1 or 1. Wraps around.
    pub fn cycle(&mut self, step: isize) {
        let n = self.tabs.len() as isize;
        self.current = (self.current as isize + step).rem_euclid(n) as usize;
    }

    pub fn swap_tabs(&mut self, a: usize, b: usize) {
        if a == b || a >= self.tabs.len() || b >= self.tabs.len() {
            return;
        }
        self.tabs.swap(a, b);
        if self.current == a {
            self.current = b;
        } else if self.current == b {
            self.current = a;
        }
    }

    /// Split the focused pane. The new shell is `id`, and it takes focus.
    pub fn split(&mut self, axis: Axis, id: u64) {
        let tab = self.tab_mut();
        if tab.grid.maximized().is_some() {
            tab.grid.restore();
        }
        if let Some((pane, _)) = tab.grid.split(axis, tab.focus, id) {
            tab.focus = pane;
        }
    }

    pub fn focus_neighbor(&mut self, direction: Direction) {
        let tab = self.tab_mut();
        if let Some(pane) = tab.grid.adjacent(tab.focus, direction) {
            tab.focus = pane;
        }
    }

    /// Zoom the focused pane, or restore it.
    pub fn zoom(&mut self) {
        let tab = self.tab_mut();
        if tab.grid.maximized().is_some() {
            tab.grid.restore();
        } else {
            tab.grid.maximize(tab.focus);
        }
    }

    /// Close the pane that shows shell `id`, in whichever tab holds it, or that tab when
    /// it is the only pane. `None` when no pane shows `id`, as for the exit of a closed shell.
    pub fn close(&mut self, id: u64) -> Option<Closed> {
        let (index, pane) = self.tabs.iter().enumerate().find_map(|(index, tab)| {
            let (pane, _) = tab.grid.iter().find(|(_, shell)| **shell == id)?;
            Some((index, *pane))
        })?;
        let tab = &mut self.tabs[index];
        if tab.grid.len() == 1 {
            return self.close_tab(index);
        }
        let (_, sibling) = tab.grid.close(pane)?;
        if tab.focus == pane {
            tab.focus = sibling;
        }
        Some(Closed::Shells(vec![id]))
    }

    /// Close tab `index`, splits included. `None` when there is no such tab.
    pub fn close_tab(&mut self, index: usize) -> Option<Closed> {
        if index >= self.tabs.len() {
            return None;
        }
        if self.tabs.len() == 1 {
            return Some(Closed::Last);
        }
        let tab = self.tabs.remove(index);
        // The current tab stays in front; closing it brings the next one, or the new last one.
        if index < self.current || self.current == self.tabs.len() {
            self.current -= 1;
        }
        Some(Closed::Shells(tab.grid.iter().map(|(_, id)| *id).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_focus_the_new_pane_and_closing_it_returns() {
        let mut desk = Desk::new(1);
        desk.split(Axis::Vertical, 2);
        assert_eq!(desk.focused_id(), 2);
        assert_eq!(desk.tab().grid.len(), 2);
        desk.focus_neighbor(Direction::Left);
        assert_eq!(desk.focused_id(), 1);
        assert!(matches!(desk.close(1), Some(Closed::Shells(ids)) if ids == [1]));
        assert_eq!(desk.focused_id(), 2);
        assert!(matches!(desk.close(2), Some(Closed::Last)));
    }

    #[test]
    fn tabs_cycle_and_a_second_tab_closes_on_its_own() {
        let mut desk = Desk::new(1);
        desk.new_tab(2);
        assert_eq!(desk.current, 1);
        desk.cycle(-1);
        assert_eq!(desk.focused_id(), 1);
        desk.swap_tabs(0, 1);
        assert_eq!(desk.focused_id(), 1);
        assert_eq!(desk.current, 1);
        desk.select(0);
        assert!(matches!(desk.close(desk.focused_id()), Some(Closed::Shells(ids)) if ids == [2]));
        assert_eq!(desk.focused_id(), 1);
    }

    #[test]
    fn a_shell_closes_only_its_own_pane_wherever_it_is() {
        let mut desk = Desk::new(1);
        desk.new_tab(2);
        desk.split(Axis::Vertical, 3);
        desk.new_tab(4);
        desk.select(1);
        assert_eq!(
            (desk.tab_of(3), desk.tab_of(4), desk.tab_of(9)),
            (Some(1), Some(2), None)
        );
        // A shell exits behind the current tab, or beside the focused pane: only its pane goes.
        assert!(matches!(desk.close(4), Some(Closed::Shells(ids)) if ids == [4]));
        assert!(matches!(desk.close(2), Some(Closed::Shells(ids)) if ids == [2]));
        assert_eq!((desk.current, desk.focused_id()), (1, 3));
        // The exit of a shell whose pane was closed already closes nothing.
        assert!(desk.close(4).is_none());
        // Closing a tab before the current one keeps the current one in front.
        assert!(matches!(desk.close_tab(0), Some(Closed::Shells(ids)) if ids == [1]));
        assert_eq!((desk.current, desk.focused_id()), (0, 3));
        assert!(desk.close_tab(1).is_none());
        // The last tab stays, so the window can still draw until the app exits.
        assert!(matches!(desk.close_tab(0), Some(Closed::Last)));
        assert_eq!(desk.focused_id(), 3);
    }

    #[test]
    fn zoom_hides_the_other_pane_until_it_is_toggled() {
        let mut desk = Desk::new(1);
        desk.split(Axis::Horizontal, 2);
        desk.zoom();
        assert_eq!(desk.tab().grid.maximized(), Some(desk.tab().focus));
        desk.zoom();
        assert_eq!(desk.tab().grid.maximized(), None);
    }
}
