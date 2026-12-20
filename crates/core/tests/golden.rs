//! Golden tests: recorded byte streams in, screen text and cell attributes out.

use std::fmt::Write;
use std::time::Duration;

use grammi_core::alacritty_terminal::grid::Scroll;
use grammi_core::alacritty_terminal::term::cell::Cell;
use grammi_core::alacritty_terminal::term::color::{COUNT, Colors};
use grammi_core::alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, NamedColor, Rgb};
use grammi_core::{PaneSize, Snapshot, Terminal};

fn size(cols: u16, rows: u16) -> PaneSize {
    PaneSize {
        cols,
        rows,
        cell_width: 8,
        cell_height: 16,
    }
}

fn terminal(cols: u16, rows: u16) -> Terminal {
    Terminal::new(size(cols, rows), 100)
}

/// Screen text, cursor, scrollback, colors set by the program, runs of non-default cell
/// attributes, zero-width marks, then events and replies. Empty sections are left out.
fn report(term: &mut Terminal) -> String {
    let mut snapshot = Snapshot::default();
    term.update_snapshot(&mut snapshot);
    let mut out = String::new();
    for line in term.screen_text().split('\n') {
        writeln!(out, "|{line}").unwrap();
    }
    writeln!(out, "cursor: {:?}", snapshot.cursor).unwrap();
    if snapshot.history_size > 0 {
        let (history, offset) = (snapshot.history_size, snapshot.display_offset);
        writeln!(out, "history: {history}, offset: {offset}").unwrap();
    }
    let colors: Vec<String> = (0..COUNT)
        .filter_map(|i| snapshot.colors[i].map(|rgb| format!("{i}={rgb}")))
        .collect();
    if !colors.is_empty() {
        writeln!(out, "colors: {}", colors.join(" ")).unwrap();
    }
    let plain = Cell::default();
    let style = |cell: &Cell| (cell.fg, cell.bg, cell.flags);
    for (row, cells) in snapshot.rows.iter().enumerate() {
        let mut col = 0;
        for run in cells.chunk_by(|a, b| style(a) == style(b)) {
            let (fg, bg, flags) = style(&run[0]);
            let mut attrs = String::new();
            if fg != plain.fg {
                write!(attrs, " fg={fg:?}").unwrap();
            }
            if bg != plain.bg {
                write!(attrs, " bg={bg:?}").unwrap();
            }
            if !flags.is_empty() {
                write!(attrs, " {flags:?}").unwrap();
            }
            if !attrs.is_empty() {
                writeln!(out, "{row}:{col}..{}{attrs}", col + run.len()).unwrap();
            }
            col += run.len();
        }
        for (col, cell) in cells.iter().enumerate() {
            if let Some(marks) = cell.zerowidth() {
                writeln!(out, "{row}:{col} zerowidth={marks:?}").unwrap();
            }
        }
    }
    let events = term.drain_events();
    if !events.is_empty() {
        writeln!(out, "events: {events:?}").unwrap();
    }
    let replies = term.drain_replies();
    if !replies.is_empty() {
        writeln!(out, "replies: {:?}", String::from_utf8_lossy(&replies)).unwrap();
    }
    out
}

/// `report` under a `-- label` line, for tests with several steps.
fn section(label: &str, term: &mut Terminal) -> String {
    format!("-- {label}\n{}\n", report(term))
}

fn golden(cols: u16, rows: u16, bytes: &[u8]) -> String {
    let mut term = terminal(cols, rows);
    term.feed(bytes);
    report(&mut term)
}

fn row_text(cells: &[Cell]) -> String {
    cells
        .iter()
        .map(|cell| cell.c)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[test]
fn plain_text_and_crlf() {
    insta::assert_snapshot!(golden(12, 3, b"hello\r\nworld"));
}

#[test]
fn line_wrap() {
    insta::assert_snapshot!(golden(10, 3, b"0123456789abcdef"));
}

#[test]
fn sgr_colors_and_styles() {
    let bytes = concat!(
        "\x1b[31mred\x1b[42mgreen\x1b[0m ",
        "\x1b[38;5;208m256\x1b[0m \x1b[38;2;10;20;30mrgb\x1b[0m\r\n",
        "\x1b[1mB\x1b[0m\x1b[3mI\x1b[0m\x1b[4mU\x1b[0m\x1b[7mR\x1b[0m ",
        "\x1b[1;3;4;7;48;5;17mall\x1b[0m",
    );
    insta::assert_snapshot!(golden(24, 3, bytes.as_bytes()));
}

#[test]
fn cursor_movement_and_erase() {
    // Erase row 1 from col 3 (CSI K), row 0 up to col 1 (CSI 1K), everything from row 2
    // down (CSI J), then write X at row 3, col 4.
    let bytes =
        b"aaaaaa\r\nbbbbbb\r\ncccccc\x1b[2;4H\x1b[K\x1b[1;2H\x1b[1K\x1b[3;1H\x1b[J\x1b[4;5HX";
    insta::assert_snapshot!(golden(8, 4, bytes));
}

#[test]
fn alternate_screen() {
    let mut term = terminal(12, 2);
    term.feed(b"main\x1b[?1049halt");
    insta::assert_snapshot!("alternate_screen_on", report(&mut term));
    term.feed(b"\x1b[?1049l");
    insta::assert_snapshot!("alternate_screen_off", report(&mut term));
}

#[test]
fn title_and_bell_events() {
    insta::assert_snapshot!(golden(10, 1, b"\x1b]0;my title\x07\x07"));
}

#[test]
fn device_attributes_reply() {
    insta::assert_snapshot!(golden(10, 1, b"\x1b[c"));
}

#[test]
fn wide_chars_take_two_cells() {
    insta::assert_snapshot!(golden(10, 1, "中😀!".as_bytes()));
}

#[test]
fn color_and_size_queries() {
    let mut term = terminal(10, 2);
    let ask = |term: &mut Terminal, query: &str| {
        term.feed(query.as_bytes());
        String::from_utf8(term.drain_replies()).unwrap()
    };
    // Built-in defaults: xterm's 256 colors and a black background.
    assert_eq!(
        ask(&mut term, "\x1b]4;196;?\x07"),
        "\x1b]4;196;rgb:ffff/0000/0000\x07"
    );
    assert_eq!(
        ask(&mut term, "\x1b]4;244;?\x07"),
        "\x1b]4;244;rgb:8080/8080/8080\x07"
    );
    assert_eq!(
        ask(&mut term, "\x1b]11;?\x07"),
        "\x1b]11;rgb:0000/0000/0000\x07"
    );
    // The theme's palette wins over the defaults, and the program's own colors over both.
    let mut theme = Colors::default();
    theme[NamedColor::Background] = Some(Rgb {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    term.set_palette(theme);
    assert_eq!(
        ask(&mut term, "\x1b]11;?\x07"),
        "\x1b]11;rgb:1212/3434/5656\x07"
    );
    assert_eq!(
        ask(&mut term, "\x1b]11;rgb:ab/cd/ef\x07\x1b]11;?\x07"),
        "\x1b]11;rgb:abab/cdcd/efef\x07"
    );
    // Text area in pixels: 2 rows of 16 px by 10 columns of 8 px.
    assert_eq!(ask(&mut term, "\x1b[14t"), "\x1b[4;32;80t");
}

#[test]
fn damage_covers_only_changed_rows() {
    let mut term = terminal(10, 5);
    let mut snapshot = Snapshot::default();
    term.feed(b"one\r\ntwo\r\n");
    term.update_snapshot(&mut snapshot);
    assert_eq!(snapshot.damaged_rows, [0, 1, 2, 3, 4]);

    term.feed(b"three");
    term.update_snapshot(&mut snapshot);
    assert_eq!(snapshot.damaged_rows, [2]);
    assert_eq!(row_text(&snapshot.rows[2]), "three");

    // A line feed also damages the row the cursor moves to.
    term.feed(b"\r\nfour");
    term.update_snapshot(&mut snapshot);
    assert_eq!(snapshot.damaged_rows, [2, 3]);
    let rows: Vec<String> = snapshot.rows.iter().map(|cells| row_text(cells)).collect();
    assert_eq!(rows, ["one", "two", "three", "four", ""]);
}

#[test]
fn unfinished_synchronized_update_shows_with_later_output() {
    let mut term = terminal(10, 1);
    term.feed(b"\x1b[?2026hx");
    assert_eq!(term.screen_text(), "", "held back until the update ends");
    std::thread::sleep(Duration::from_millis(200)); // past its 150 ms timeout
    term.feed(b"y");
    assert_eq!(term.screen_text(), "xy");
}

#[test]
fn snapshot_follows_the_scrolled_viewport() {
    let mut term = terminal(10, 3);
    term.feed(b"l0\r\nl1\r\nl2\r\nl3\r\nl4");
    term.term_mut().scroll_display(Scroll::Delta(2));
    let mut snapshot = Snapshot::default();
    term.update_snapshot(&mut snapshot);
    let rows: Vec<String> = snapshot.rows.iter().map(|cells| row_text(cells)).collect();
    assert_eq!(rows, ["l0", "l1", "l2"]);
    assert_eq!(term.screen_text(), "l0\nl1\nl2");
    assert_eq!((snapshot.display_offset, snapshot.history_size), (2, 2));
    assert_eq!(
        snapshot.cursor, None,
        "the cursor's row (l4) is below the view"
    );
}

#[test]
fn resize_reflows_wrapped_lines() {
    let mut term = terminal(10, 3);
    term.feed(b"$ ls\r\n0123456789abcde");
    let mut out = String::new();
    // At 4 columns the wrapped line needs more rows than the screen has, so its top part
    // goes to scrollback; widening again pulls it back.
    for (cols, rows) in [(10, 3), (20, 3), (4, 3), (10, 3)] {
        term.resize(size(cols, rows));
        out += &section(&format!("{cols}x{rows}"), &mut term);
    }
    insta::assert_snapshot!(out);
}

#[test]
fn scrollback_grows_scrolls_and_is_capped() {
    let mut term = Terminal::new(size(10, 2), 3);
    let mut out = String::new();
    term.feed(b"l0\r\nl1\r\nl2\r\nl3");
    out += &section("4 lines on 2 rows", &mut term);
    term.term_mut().scroll_display(Scroll::Delta(1));
    out += &section("scrolled up 1", &mut term);
    term.feed(b"\r\nl4");
    out += &section("output while scrolled up keeps the view", &mut term);
    term.term_mut().scroll_display(Scroll::Delta(100));
    out += &section("past the top: stops at the oldest line", &mut term);
    term.term_mut().scroll_display(Scroll::Bottom);
    term.feed(b"\r\nl5\r\nl6\r\nl7\r\nl8\r\nl9");
    out += &section("history capped at 3 lines", &mut term);
    term.term_mut().scroll_display(Scroll::Top);
    out += &section("top of the capped history", &mut term);
    insta::assert_snapshot!(out);
}

#[test]
fn alternate_screen_adds_no_scrollback() {
    let mut term = terminal(10, 2);
    let mut out = String::new();
    term.feed(b"p0\r\np1\r\np2");
    out += &section("primary", &mut term);
    term.feed(b"\x1b[?1049ha0\r\na1\r\na2\r\na3");
    out += &section("alternate, 4 lines on 2 rows", &mut term);
    term.feed(b"\x1b[?1049l");
    out += &section("primary again", &mut term);
    insta::assert_snapshot!(out);
}

#[test]
fn decscusr_sets_the_cursor_shape() {
    let mut term = terminal(4, 1);
    let mut snapshot = Snapshot::default();
    let shapes: Vec<String> = ["\x1b[2 q", "\x1b[4 q", "\x1b[6 q", "\x1b[0 q", "\x1b[?25l"]
        .into_iter()
        .map(|seq| {
            term.feed(seq.as_bytes());
            term.update_snapshot(&mut snapshot);
            format!("{seq:?}: {:?}", snapshot.cursor.map(|cursor| cursor.shape))
        })
        .collect();
    insta::assert_snapshot!(shapes.join("\n"));
}

#[test]
fn wide_char_at_line_end_wraps_after_a_leading_spacer() {
    let mut term = terminal(5, 2);
    let mut out = String::new();
    term.feed("abcd中!".as_bytes());
    out += &section("5 columns", &mut term);
    term.resize(size(8, 2));
    out += &section("widened to 8 columns", &mut term);
    insta::assert_snapshot!(out);
}

#[test]
fn combining_marks_join_the_cell_before() {
    // After a narrow char, after a wide char (not its spacer), and in the last column.
    insta::assert_snapshot!(golden(6, 2, "e\u{301}中\u{301}abe\u{301}".as_bytes()));
}

#[test]
fn osc_colors_reach_the_snapshot() {
    let mut term = terminal(10, 1);
    let mut theme = Colors::default();
    theme[NamedColor::Background] = Some(Rgb {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    term.set_palette(theme);
    let mut out = String::new();
    term.feed(b"\x1b]4;1;rgb:ff/00/00\x07\x1b]10;rgb:aa/bb/cc\x07\x1b]11;#010203\x07");
    out += &section("OSC 4 (color 1), 10 (fg) and 11 (bg) set", &mut term);
    term.feed(b"\x1b]111\x07\x1b]11;?\x07");
    out += &section("OSC 111 resets bg: the query gets the theme's", &mut term);
    insta::assert_snapshot!(out);
}

#[test]
fn scrolling_the_display_damages_every_row() {
    let mut term = terminal(10, 3);
    let mut snapshot = Snapshot::default();
    term.feed(b"l0\r\nl1\r\nl2\r\nl3\r\nl4");
    term.update_snapshot(&mut snapshot);
    for (scroll, top) in [(Scroll::Delta(1), "l1"), (Scroll::Bottom, "l2")] {
        term.term_mut().scroll_display(scroll);
        term.update_snapshot(&mut snapshot);
        assert_eq!(snapshot.damaged_rows, [0, 1, 2]);
        assert_eq!(row_text(&snapshot.rows[0]), top);
    }
    // Already at the bottom: nothing moves, and only the cursor's row is damaged.
    term.term_mut().scroll_display(Scroll::Delta(-1));
    term.update_snapshot(&mut snapshot);
    assert_eq!(snapshot.damaged_rows, [2]);
}

#[test]
fn scroll_region_below_the_top_leaves_a_scrolled_back_view() {
    let mut term = terminal(10, 3);
    term.feed(b"l0\r\nl1\r\nl2\r\nl3\r\nl4");
    term.term_mut().scroll_display(Scroll::Delta(1));
    // Row 1 pinned, rows 2-3 scroll by 5 lines. Nothing enters the history, so the view stays.
    term.feed(b"\x1b[2;3r\x1b[3;1H\n\n\n\n\n");
    let mut snapshot = Snapshot::default();
    term.update_snapshot(&mut snapshot);
    assert_eq!((snapshot.display_offset, snapshot.history_size), (1, 2));
    let rows: Vec<String> = snapshot.rows.iter().map(|cells| row_text(cells)).collect();
    assert_eq!(rows, ["l1", "l2", ""]);
}

#[test]
fn options_set_the_default_cursor_and_cap_the_history() {
    let mut term = terminal(10, 2);
    let beam = CursorStyle {
        shape: CursorShape::Beam,
        blinking: true,
    };
    term.set_options(100, beam);
    for line in 0..20 {
        term.feed(format!("l{line}\r\n").as_bytes());
    }
    let mut snapshot = Snapshot::default();
    let cursor = |term: &mut Terminal, snapshot: &mut Snapshot| {
        term.update_snapshot(snapshot);
        snapshot.cursor.map(|c| (c.shape, c.blinking))
    };
    assert_eq!(
        cursor(&mut term, &mut snapshot),
        Some((CursorShape::Beam, true))
    );
    // The program's choice wins until it resets to the default (DECSCUSR 0).
    term.feed(b"\x1b[2 q");
    assert_eq!(
        cursor(&mut term, &mut snapshot),
        Some((CursorShape::Block, false))
    );
    term.feed(b"\x1b[0 q");
    assert_eq!(
        cursor(&mut term, &mut snapshot),
        Some((CursorShape::Beam, true))
    );

    assert_eq!(snapshot.history_size, 19);
    term.set_options(5, CursorStyle::default());
    term.update_snapshot(&mut snapshot);
    assert_eq!(snapshot.history_size, 5);
}
