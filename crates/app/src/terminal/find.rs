//! Scrollback search. A plain query is escaped so it matches the text, not a regex.
//! The match becomes the selection, which is what the view already highlights.

use myterm_core::alacritty_terminal::grid::{Dimensions, Scroll};
use myterm_core::alacritty_terminal::index::{Column, Direction, Point, Side};
use myterm_core::alacritty_terminal::selection::{Selection, SelectionType};
use myterm_core::alacritty_terminal::term::search::RegexSearch;

/// The pattern `term.search_next` compiles. `regex` keeps `query` as the user wrote it.
pub fn pattern(query: &str, regex: bool) -> String {
    if regex {
        return query.to_owned();
    }
    let mut out = String::new();
    for c in query.chars() {
        if r"\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Select the next match. `from_top` starts over (the query changed); otherwise the
/// search continues past the current selection. `Err` is a regex that does not compile.
pub fn step(
    term: &mut myterm_core::Term,
    query: &str,
    regex: bool,
    forward: bool,
    from_top: bool,
) -> Result<bool, ()> {
    if query.is_empty() {
        return Ok(false);
    }
    let mut compiled = RegexSearch::new(&pattern(query, regex)).map_err(|_| ())?;
    let origin = origin(term, forward, from_top);
    let (direction, side) = if forward {
        (Direction::Right, Side::Left)
    } else {
        (Direction::Left, Side::Right)
    };
    let Some(hit) = term.search_next(&mut compiled, origin, direction, side, None) else {
        return Ok(false);
    };
    let (start, end) = (*hit.start(), *hit.end());
    term.selection = Some(Selection::new(SelectionType::Simple, start, Side::Left));
    if let Some(selection) = term.selection.as_mut() {
        selection.update(end, Side::Right);
    }
    reveal(term, start);
    Ok(true)
}

fn origin(term: &myterm_core::Term, forward: bool, from_top: bool) -> Point {
    if !from_top
        && let Some(range) = term
            .selection
            .as_ref()
            .and_then(|selection| selection.to_range(term))
    {
        return if forward {
            past(range.end, term.columns())
        } else {
            range.start
        };
    }
    if forward {
        Point::new(term.topmost_line(), Column(0))
    } else {
        Point::new(
            term.bottommost_line(),
            Column(term.columns().saturating_sub(1)),
        )
    }
}

/// The cell after `point`, wrapping to the next line.
fn past(mut point: Point, columns: usize) -> Point {
    if point.column.0 + 1 >= columns {
        Point::new(point.line + 1, Column(0))
    } else {
        point.column += 1;
        point
    }
}

/// Scroll until `point` is on screen.
fn reveal(term: &mut myterm_core::Term, point: Point) {
    let offset = term.grid().display_offset() as i32;
    let rows = term.screen_lines() as i32;
    let row = point.line.0 + offset;
    let delta = if row < 0 {
        -row
    } else if row >= rows {
        rows - 1 - row
    } else {
        return;
    };
    term.scroll_display(Scroll::Delta(delta));
}

#[cfg(test)]
mod tests {
    use myterm_core::{PaneSize, Terminal};

    use super::*;

    #[test]
    fn a_plain_query_is_escaped_and_a_regex_is_not() {
        assert_eq!(pattern("a.b", false), r"a\.b");
        assert_eq!(pattern("a.b", true), "a.b");
    }

    #[test]
    fn search_selects_the_match_and_the_next_one() {
        let mut terminal = Terminal::new(
            PaneSize {
                cols: 40,
                rows: 6,
                cell_width: 8,
                cell_height: 16,
            },
            10,
        );
        terminal.feed(b"one two one\r\n");
        assert_eq!(
            step(terminal.term_mut(), "one", false, true, true),
            Ok(true)
        );
        assert_eq!(
            terminal.term().selection_to_string().as_deref(),
            Some("one")
        );
        assert_eq!(
            step(terminal.term_mut(), "one", false, true, false),
            Ok(true)
        );
        // The second "one" is the selection; the first is still on the line before it.
        assert_eq!(
            terminal.term().selection_to_string().as_deref(),
            Some("one")
        );
        assert!(step(terminal.term_mut(), "(", true, true, true).is_err());
    }
}
