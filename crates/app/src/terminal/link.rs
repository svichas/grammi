//! OSC 8 hyperlinks and URLs typed in a row. Cmd+click opens them.

use myterm_core::alacritty_terminal::term::cell::{Cell, Flags};

/// The URL at column `col`, if it is one this terminal will open.
pub fn at(cells: &[Cell], col: usize) -> Option<String> {
    let cell = cells.get(col)?;
    if let Some(link) = cell.hyperlink() {
        return openable(link.uri()).map(str::to_owned);
    }
    let (text, cols) = plain(cells);
    url_covering(&text, &cols, col).map(str::to_owned)
}

/// `http`, `https` and `mailto` only: `/usr/bin/open` would otherwise launch files.
fn openable(url: &str) -> Option<&str> {
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
        .then_some(url)
}

/// The row as text, and the column of each character. Wide-char spacers are skipped.
fn plain(cells: &[Cell]) -> (String, Vec<usize>) {
    let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
    let mut text = String::new();
    let mut cols = Vec::new();
    for (col, cell) in cells.iter().enumerate() {
        if cell.flags.intersects(spacer) || cell.c == '\t' {
            continue;
        }
        text.push(cell.c);
        cols.push(col);
        // Combining marks sit on the cell before them and have no column of their own.
    }
    (text, cols)
}

/// The URL in `text` whose characters include `col`.
fn url_covering<'a>(text: &'a str, cols: &[usize], col: usize) -> Option<&'a str> {
    let mut rest = text;
    let mut index = 0;
    while let Some(start) = find_scheme(rest) {
        let from = index + start;
        let tail = &rest[start..];
        let len = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .unwrap_or(tail.len());
        let url = &tail[..len];
        let covers = cols
            .iter()
            .skip(from)
            .take(url.chars().count())
            .any(|c| *c == col);
        if covers {
            return openable(url);
        }
        index = from + url.chars().count();
        rest = &tail[len..];
    }
    None
}

fn find_scheme(text: &str) -> Option<usize> {
    ["https://", "http://", "mailto:"]
        .iter()
        .filter_map(|scheme| text.find(scheme))
        .min()
}

#[cfg(test)]
mod tests {
    use myterm_core::alacritty_terminal::term::cell::Hyperlink;

    use super::*;

    fn row(text: &str) -> Vec<Cell> {
        text.chars()
            .map(|c| Cell {
                c,
                ..Cell::default()
            })
            .collect()
    }

    #[test]
    fn a_url_is_the_word_around_the_click() {
        let cells = row("see https://example.com/a next");
        let start = "see ".len();
        assert_eq!(at(&cells, start), Some("https://example.com/a".into()));
        assert_eq!(at(&cells, start + 8), Some("https://example.com/a".into()));
        assert_eq!(at(&cells, 0), None);
    }

    #[test]
    fn an_osc8_link_wins_and_other_schemes_do_not_open() {
        let mut cells = row("docs");
        cells[1].set_hyperlink(Some(Hyperlink::new(
            Option::<String>::None,
            "https://example.com".into(),
        )));
        assert_eq!(at(&cells, 1).as_deref(), Some("https://example.com"));
        cells[2].set_hyperlink(Some(Hyperlink::new(
            Option::<String>::None,
            "file:///etc/passwd".into(),
        )));
        assert_eq!(at(&cells, 2), None);
    }
}
