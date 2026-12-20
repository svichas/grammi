//! Prompt lines marked by shell integration: jump to one, copy the last output,
//! and which visible rows failed.

use grammi_core::Term;
use grammi_core::alacritty_terminal::grid::{Dimensions, Scroll};
use grammi_core::alacritty_terminal::index::{Column, Line};
use grammi_core::alacritty_terminal::term::cell::Flags;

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

/// `Scroll::Delta` that puts `line` at the top of the view. A line still on the
/// live screen scrolls back to the bottom, where it is visible.
pub fn scroll_delta(display_offset: usize, history: usize, line: i32) -> Scroll {
    let target = if line >= 0 {
        0
    } else {
        (-line).min(history as i32) as usize
    };
    Scroll::Delta(target as i32 - display_offset as i32)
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

#[cfg(test)]
mod tests {
    use super::*;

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
