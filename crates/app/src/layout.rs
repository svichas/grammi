//! Tabs and the split of each tab. The shells live elsewhere, keyed by the `u64`
//! this stores in the grid.

use iced::widget::pane_grid::{self, Axis, Direction, Node, Pane, Split};

pub struct Desk {
    pub tabs: Vec<Tab>,
    pub current: usize,
}

pub struct Tab {
    /// Its first shell's number, which stays its own when it moves or that shell closes.
    pub id: u64,
    pub grid: pane_grid::State<u64>,
    pub focus: Pane,
    /// A name the user typed. `None` means the automatic title.
    pub name: Option<String>,
}

/// What [`Desk::close`] or [`Desk::close_tab`] removed.
pub enum Closed {
    /// The pane of this shell. The rest of its tab is still open.
    Pane(u64),
    /// This tab. Another one is still open.
    Tab(Tab),
    /// It was the last tab. The desk keeps it, so the window can still draw until the app exits.
    Last,
}

impl Desk {
    pub fn new(id: u64) -> Self {
        Self {
            tabs: vec![Tab::new(id)],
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

    /// Where the tab with this [`Tab::id`] is now.
    pub fn position(&self, tab: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == tab)
    }

    pub fn new_tab(&mut self, id: u64) {
        self.tabs.push(Tab::new(id));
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

    /// Move tab `from` to place `to`. The current tab stays in front.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let front = self.tab().id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.current = self.position(front).expect("the current tab");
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
            tab.focus_pane(pane);
        }
    }

    /// Focus the next pane (`step` 1) or the one before (-1), left to right and top to bottom.
    /// Wraps around.
    pub fn cycle_panes(&mut self, step: isize) {
        let tab = self.tab_mut();
        let mut panes = Vec::new();
        in_order(tab.grid.layout(), &mut panes);
        let at = panes.iter().position(|pane| *pane == tab.focus);
        let next = (at.unwrap_or(0) as isize + step).rem_euclid(panes.len() as isize);
        tab.focus_pane(panes[next as usize]);
    }

    /// Move the closest divider around the focused pane a step towards `direction`.
    pub fn resize(&mut self, direction: Direction) {
        let (axis, step) = match direction {
            Direction::Left => (Axis::Vertical, -0.05),
            Direction::Right => (Axis::Vertical, 0.05),
            Direction::Up => (Axis::Horizontal, -0.05),
            Direction::Down => (Axis::Horizontal, 0.05),
        };
        let tab = self.tab_mut();
        let around = split_around(tab.grid.layout(), tab.focus, axis).flatten();
        if let Some((split, ratio)) = around {
            tab.grid.resize(split, (ratio + step).clamp(0.1, 0.9));
        }
    }

    /// Give the panes beside each other the same width, and those above each other the same
    /// height.
    pub fn even_panes(&mut self) {
        let tab = self.tab_mut();
        let mut ratios = Vec::new();
        even(tab.grid.layout(), &mut ratios);
        for (split, ratio) in ratios {
            tab.grid.resize(split, ratio);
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
        Some(Closed::Pane(id))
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
        Some(Closed::Tab(tab))
    }
}

impl Tab {
    fn new(id: u64) -> Self {
        let (grid, focus) = pane_grid::State::new(id);
        Self {
            id,
            grid,
            focus,
            name: None,
        }
    }

    /// Focus `pane`. While one pane fills the tab the zoom moves along, so the keyboard never
    /// goes to a pane that is not on screen.
    fn focus_pane(&mut self, pane: Pane) {
        self.focus = pane;
        if self.grid.maximized().is_some() {
            self.grid.maximize(pane);
        }
    }
}

fn in_order(node: &Node, panes: &mut Vec<Pane>) {
    match node {
        Node::Pane(pane) => panes.push(*pane),
        Node::Split { a, b, .. } => {
            in_order(a, panes);
            in_order(b, panes);
        }
    }
}

/// `None` when `pane` is not in `node`, else the innermost split along `axis` that holds it.
fn split_around(node: &Node, pane: Pane, axis: Axis) -> Option<Option<(Split, f32)>> {
    match node {
        Node::Pane(here) => (*here == pane).then_some(None),
        Node::Split {
            id,
            axis: along,
            ratio,
            a,
            b,
        } => {
            let inner = split_around(a, pane, axis).or_else(|| split_around(b, pane, axis))?;
            Some(inner.or((*along == axis).then_some((*id, *ratio))))
        }
    }
}

/// The ratio for each split that makes its panes the same size.
fn even(node: &Node, ratios: &mut Vec<(Split, f32)>) {
    /// How many panes are in a line along `axis`.
    fn across(node: &Node, axis: Axis) -> usize {
        match node {
            Node::Split {
                axis: along, a, b, ..
            } if *along == axis => across(a, axis) + across(b, axis),
            Node::Split { a, b, .. } => across(a, axis).max(across(b, axis)),
            Node::Pane(_) => 1,
        }
    }
    if let Node::Split { id, axis, a, b, .. } = node {
        let (first, second) = (across(a, *axis) as f32, across(b, *axis) as f32);
        ratios.push((*id, first / (first + second)));
        even(a, ratios);
        even(b, ratios);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_cycle_in_reading_order_and_the_zoom_follows() {
        // 1 | 2
        // 3 |    Pane 2 was there before 3, so this order is not that of the numbers.
        let mut desk = Desk::new(1);
        desk.split(Axis::Vertical, 2);
        desk.focus_neighbor(Direction::Left);
        desk.split(Axis::Horizontal, 3);
        desk.focus_neighbor(Direction::Up);
        assert_eq!(desk.focused_id(), 1);
        let mut walk = |step| {
            desk.cycle_panes(step);
            desk.focused_id()
        };
        assert_eq!([walk(1), walk(1), walk(1)], [3, 2, 1]);
        assert_eq!(walk(-1), 2);
        desk.zoom();
        desk.cycle_panes(1);
        assert_eq!(desk.tab().grid.maximized(), Some(desk.tab().focus));
        desk.focus_neighbor(Direction::Right);
        assert_eq!(desk.focused_id(), 2);
        assert_eq!(desk.tab().grid.maximized(), Some(desk.tab().focus));
    }

    #[test]
    fn keys_move_the_divider_around_the_focused_pane() {
        fn ratios(node: &Node, out: &mut Vec<f32>) {
            if let Node::Split { ratio, a, b, .. } = node {
                out.push((ratio * 100.0).round() / 100.0);
                ratios(a, out);
                ratios(b, out);
            }
        }
        let ratios = |desk: &Desk| {
            let mut out = Vec::new();
            ratios(desk.tab().grid.layout(), &mut out);
            out
        };
        // Three columns, the last one split in two: 1 | 2 | 3 over 4.
        let mut desk = Desk::new(1);
        desk.split(Axis::Vertical, 2);
        desk.split(Axis::Vertical, 3);
        desk.split(Axis::Horizontal, 4);
        assert_eq!(ratios(&desk), [0.5, 0.5, 0.5]);
        desk.resize(Direction::Left);
        desk.resize(Direction::Down);
        assert_eq!(ratios(&desk), [0.5, 0.45, 0.55]);
        // Pane 1 has no divider above or below it.
        desk.cycle_panes(1);
        assert_eq!(desk.focused_id(), 1);
        desk.resize(Direction::Up);
        desk.resize(Direction::Right);
        assert_eq!(ratios(&desk), [0.55, 0.45, 0.55]);
        desk.even_panes();
        assert_eq!(ratios(&desk), [0.33, 0.5, 0.5]);
        for _ in 0..20 {
            desk.resize(Direction::Left);
        }
        assert_eq!(ratios(&desk)[0], 0.1);
    }

    #[test]
    fn splits_focus_the_new_pane_and_closing_it_returns() {
        let mut desk = Desk::new(1);
        desk.split(Axis::Vertical, 2);
        assert_eq!(desk.focused_id(), 2);
        assert_eq!(desk.tab().grid.len(), 2);
        desk.focus_neighbor(Direction::Left);
        assert_eq!(desk.focused_id(), 1);
        assert!(matches!(desk.close(1), Some(Closed::Pane(1))));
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
        desk.move_tab(0, 1);
        assert_eq!(desk.focused_id(), 1);
        assert_eq!(desk.current, 1);
        desk.select(0);
        assert!(matches!(desk.close(desk.focused_id()), Some(Closed::Tab(tab)) if tab.id == 2));
        assert_eq!(desk.focused_id(), 1);
    }

    #[test]
    fn a_moved_tab_passes_the_others_and_the_front_one_stays() {
        let order = |desk: &Desk| desk.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
        let mut desk = Desk::new(1);
        (2..=4).for_each(|id| desk.new_tab(id));
        desk.select(1);
        desk.move_tab(0, 2);
        assert_eq!((order(&desk), desk.focused_id()), (vec![2, 3, 1, 4], 2));
        desk.move_tab(0, 3);
        assert_eq!((order(&desk), desk.focused_id()), (vec![3, 1, 4, 2], 2));
        desk.move_tab(0, 4);
        assert_eq!(order(&desk), [3, 1, 4, 2]);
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
        assert!(matches!(desk.close(4), Some(Closed::Tab(tab)) if tab.id == 4));
        assert!(matches!(desk.close(2), Some(Closed::Pane(2))));
        assert_eq!((desk.current, desk.focused_id()), (1, 3));
        // The exit of a shell whose pane was closed already closes nothing.
        assert!(desk.close(4).is_none());
        // Closing a tab before the current one keeps the current one in front.
        assert!(matches!(desk.close_tab(0), Some(Closed::Tab(tab)) if tab.id == 1));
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
