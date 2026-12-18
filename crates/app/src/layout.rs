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

/// What [`Desk::close_focused`] removed.
pub enum Closed {
    /// One split; the tab stays.
    Pane(u64),
    /// The tab, and every shell it held.
    Tab(Vec<u64>),
    /// That was the last tab.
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

    /// Close a whole tab, splits included.
    pub fn close_tab(&mut self, index: usize) -> Closed {
        if index >= self.tabs.len() {
            return Closed::Pane(0);
        }
        self.current = index;
        let ids: Vec<u64> = self.tabs[index].grid.iter().map(|(_, id)| *id).collect();
        // Drop every split by closing down to one, then the tab.
        while self.tabs[index].grid.len() > 1 {
            let focus = self.tabs[index].focus;
            let (_, sibling) = self.tabs[index].grid.close(focus).expect("split");
            self.tabs[index].focus = sibling;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            return Closed::Last;
        }
        self.current = index.min(self.tabs.len() - 1);
        Closed::Tab(ids)
    }

    pub fn close_focused(&mut self) -> Closed {
        let tab = self.tab_mut();
        if tab.grid.len() > 1 {
            let id = *tab.grid.get(tab.focus).expect("focused pane");
            let (_, sibling) = tab.grid.close(tab.focus).expect("close a split");
            tab.focus = sibling;
            return Closed::Pane(id);
        }
        let index = self.current;
        let ids: Vec<u64> = self.tabs[index].grid.iter().map(|(_, id)| *id).collect();
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            return Closed::Last;
        }
        self.current = index.min(self.tabs.len() - 1);
        Closed::Tab(ids)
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
        assert!(matches!(desk.close_focused(), Closed::Pane(1)));
        assert_eq!(desk.focused_id(), 2);
        assert!(matches!(desk.close_focused(), Closed::Last));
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
        assert!(matches!(desk.close_focused(), Closed::Tab(ids) if ids == vec![2]));
        assert_eq!(desk.focused_id(), 1);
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
