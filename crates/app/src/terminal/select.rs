//! Mouse selection. The grid work is `alacritty_terminal`'s; this decides which
//! kind of selection a click is, and turns viewport cells into its points.

use std::time::{Duration, Instant};

use grammi_core::Snapshot;
use grammi_core::alacritty_terminal::index::{Column, Point, Side};
use grammi_core::alacritty_terminal::selection::{Selection, SelectionType};
use grammi_core::alacritty_terminal::term::viewport_to_point;

/// A click is another click of a run when it lands on the same cell this soon.
const REPEAT: Duration = Duration::from_millis(400);

/// What the mouse is doing to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    /// A press. `clicks` is 1, 2 (word) or 3 (line). `block` is Option-drag.
    Begin {
        cell: (usize, usize),
        clicks: u8,
        block: bool,
    },
    /// The pointer moved while the button is down.
    To((usize, usize)),
    /// The button went up.
    End,
}

/// The previous click in a run: when, where, and which click it was (1–3).
pub type Click = (Instant, (usize, usize), u8);

/// The click number at `cell` now, and the run to remember for the next one.
pub fn clicks(last: Option<Click>, cell: (usize, usize)) -> (u8, Click) {
    let now = Instant::now();
    let n = match last {
        Some((at, prev, n)) if prev == cell && now.saturating_duration_since(at) < REPEAT => {
            n % 3 + 1
        }
        _ => 1,
    };
    (n, (now, cell, n))
}

/// Word and line clicks expand; Option forces a rectangle.
pub fn kind(clicks: u8, block: bool) -> SelectionType {
    if block {
        SelectionType::Block
    } else {
        match clicks {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        }
    }
}

/// The grid point under viewport cell `(column, row)`.
pub fn point(snapshot: &Snapshot, (col, row): (usize, usize)) -> Point {
    viewport_to_point(snapshot.display_offset, Point::new(row, Column(col)))
}

/// Apply `select` to the terminal. The caller copies the snapshot afterwards.
pub fn apply(term: &mut grammi_core::Term, snapshot: &Snapshot, select: Select) {
    match select {
        Select::Begin {
            cell,
            clicks,
            block,
        } => {
            let point = point(snapshot, cell);
            term.selection = Some(Selection::new(kind(clicks, block), point, Side::Left));
        }
        Select::To(cell) => {
            let point = point(snapshot, cell);
            if let Some(selection) = term.selection.as_mut() {
                selection.update(point, Side::Right);
            }
        }
        Select::End => {}
    }
}

#[cfg(test)]
mod tests {
    use grammi_core::{PaneSize, Terminal};

    use super::*;

    fn size() -> PaneSize {
        PaneSize {
            cols: 20,
            rows: 4,
            cell_width: 8,
            cell_height: 16,
        }
    }

    #[test]
    fn clicks_repeat_on_the_same_cell_then_wrap() {
        let (n, last) = clicks(None, (1, 2));
        assert_eq!(n, 1);
        let (n, last) = clicks(Some(last), (1, 2));
        assert_eq!(n, 2);
        let (n, last) = clicks(Some(last), (1, 2));
        assert_eq!(n, 3);
        let (n, _) = clicks(Some(last), (1, 2));
        assert_eq!(n, 1);
        let (n, _) = clicks(Some(last), (3, 3));
        assert_eq!(n, 1);
    }

    #[test]
    fn option_forces_a_block_and_repeats_expand() {
        assert_eq!(kind(1, false), SelectionType::Simple);
        assert_eq!(kind(2, false), SelectionType::Semantic);
        assert_eq!(kind(3, false), SelectionType::Lines);
        assert_eq!(kind(2, true), SelectionType::Block);
    }

    #[test]
    fn a_drag_copies_the_cells_it_covers() {
        let mut terminal = Terminal::new(size(), 10);
        terminal.feed(b"hello world");
        let mut snapshot = Snapshot::default();
        terminal.update_snapshot(&mut snapshot);
        apply(
            terminal.term_mut(),
            &snapshot,
            Select::Begin {
                cell: (0, 0),
                clicks: 1,
                block: false,
            },
        );
        apply(terminal.term_mut(), &snapshot, Select::To((4, 0)));
        assert_eq!(
            terminal.term().selection_to_string().as_deref(),
            Some("hello")
        );
    }

    #[test]
    fn a_double_click_selects_the_word() {
        let mut terminal = Terminal::new(size(), 10);
        terminal.feed(b"hello world");
        let mut snapshot = Snapshot::default();
        terminal.update_snapshot(&mut snapshot);
        apply(
            terminal.term_mut(),
            &snapshot,
            Select::Begin {
                cell: (1, 0),
                clicks: 2,
                block: false,
            },
        );
        assert_eq!(
            terminal.term().selection_to_string().as_deref(),
            Some("hello")
        );
    }
}
