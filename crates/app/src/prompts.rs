//! Prompt lines marked by shell integration: jump to one, copy the last output,
//! and which visible rows failed. Also selecting and clearing whole lines.

use grammi_core::Term;
use grammi_core::alacritty_terminal::grid::Dimensions;
use grammi_core::alacritty_terminal::index::{Column, Line};
use grammi_core::alacritty_terminal::term::cell::Flags;
use grammi_core::alacritty_terminal::vte::ansi::{ClearMode, Handler, LineClearMode};

/// The prompt to land on. `anchor` is the one we jumped to last; without it,
/// `previous` is the prompt above `cursor` and next is the one below.
pub fn step(lines: &[i32], anchor: Option<usize>, cursor: i32, previous: bool) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    if let Some(index) = anchor {
        let index = index.min(lines.len() - 1);
        return if previous {
            index.checked_sub(1)
        } else {
            (index + 1 < lines.len()).then_some(index + 1)
        };
    }
    if previous {
        lines.iter().rposition(|line| *line < cursor)
    } else {
        lines.iter().position(|line| *line > cursor)
    }
}

/// How far back to scroll to put `line` at the top of the view. A line still on the live
/// screen is visible at the bottom.
pub fn offset_of(line: i32, history: usize) -> usize {
    usize::try_from(-line).unwrap_or(0).min(history)
}

/// Viewport rows that show a failed command.
pub fn failed_rows(prompts: &[(i32, bool)], offset: i32, rows: i32) -> Vec<usize> {
    prompts
        .iter()
        .filter_map(|(line, failed)| {
            let row = line + offset;
            (*failed && row >= 0 && row < rows).then_some(row as usize)
        })
        .collect()
}

/// The last finished command's output: the lines after its prompt and before
/// the next one. `None` when there is nothing to copy.
pub fn last_output(term: &Term, prompts: &[(i32, bool)]) -> Option<(String, i32, i32)> {
    let lines: Vec<i32> = prompts.iter().map(|(line, _)| *line).collect();
    let cursor = term.grid().cursor.point.line.0;
    let current = lines.iter().rposition(|line| *line <= cursor)?;
    if current == 0 {
        return None;
    }
    let start = lines[current - 1] + 1;
    let end = lines[current] - 1;
    if end < start {
        return None;
    }
    let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
    let grid = term.grid();
    let mut text = String::new();
    for line in start..=end {
        if !text.is_empty() {
            text.push('\n');
        }
        for cell in &grid[Line(line)] {
            if cell.flags.intersects(spacers) {
                continue;
            }
            text.push(cell.c);
            text.extend(cell.zerowidth().into_iter().flatten());
        }
        while text.ends_with(' ') {
            text.pop();
        }
    }
    Some((text, start, end))
}

/// Select `start..=end` so the copied output is visible. Columns are the whole line.
pub fn select_lines(term: &mut Term, start: i32, end: i32) {
    use grammi_core::alacritty_terminal::index::{Point, Side};
    use grammi_core::alacritty_terminal::selection::{Selection, SelectionType};
    let last = Column(term.columns().saturating_sub(1));
    let mut selection = Selection::new(
        SelectionType::Simple,
        Point::new(Line(start), Column(0)),
        Side::Left,
    );
    selection.update(Point::new(Line(end), last), Side::Right);
    term.selection = Some(selection);
}

/// Empty the scrollback and the screen, but for the line with the cursor: that moves to the
/// top. A shell at a prompt draws its prompt again, all lines of it, so `redrawn` clears it too.
pub fn clear(term: &mut Term, redrawn: bool) {
    let rows = Line(term.screen_lines() as i32);
    let grid = term.grid_mut();
    let above = grid.cursor.point.line.0 as usize;
    grid.scroll_up(&(Line(0)..rows), above);
    grid.cursor.point.line = Line(0);
    if redrawn {
        term.clear_line(LineClearMode::All);
    }
    term.clear_screen(ClearMode::Saved);
}

#[cfg(test)]
mod tests {
    use grammi_core::{PaneConfig, Terminal};

    use super::*;

    #[test]
    fn a_jump_puts_the_line_on_top_and_stays_in_the_scrollback() {
        assert_eq!(offset_of(-30, 100), 30);
        assert_eq!(offset_of(-30, 20), 20);
        assert_eq!(offset_of(4, 100), 0);
    }

    #[test]
    fn clearing_keeps_only_the_line_with_the_cursor() {
        let mut terminal = Terminal::new(PaneConfig::default().size, 100);
        let history = |terminal: &Terminal| terminal.term().grid().history_size();
        let output = "line\r\n".repeat(60) + "half a li";
        terminal.feed(output.as_bytes());
        clear(terminal.term_mut(), false);
        assert_eq!(
            (terminal.screen_text().trim(), history(&terminal)),
            ("half a li", 0)
        );
        // The program goes on where it was.
        terminal.feed(b"ne\r\nnext");
        let text = terminal.screen_text();
        assert_eq!(
            text.lines().take(2).collect::<Vec<_>>(),
            ["half a line", "next"]
        );

        clear(terminal.term_mut(), true);
        assert_eq!((terminal.screen_text().trim(), history(&terminal)), ("", 0));
        // What a shell answers Ctrl+L with. alacritty moves one blank line into the scrollback.
        terminal.feed(b"\x1b[H\x1b[2J~/src\r\n% ");
        assert!(terminal.screen_text().starts_with("~/src"));
        assert_eq!(history(&terminal), 1);
    }

    #[test]
    fn jumps_walk_the_prompt_list() {
        let lines = [-30, -10, 4];
        assert_eq!(step(&lines, None, 4, true), Some(1));
        assert_eq!(step(&lines, Some(1), 4, true), Some(0));
        assert_eq!(step(&lines, Some(0), 4, true), None);
        assert_eq!(step(&lines, None, 4, false), None);
        assert_eq!(step(&lines, Some(1), 4, false), Some(2));
    }
}
