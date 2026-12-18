//! Drawing a [`Snapshot`].
//!
//! It draws with `fill_quad` / `fill_text` instead of a `canvas::Cache`. Nearly
//! every redraw follows a snapshot change (output, or the echo of a key), so a
//! whole-screen cache would be rebuilt almost every frame for nothing. Drawing
//! directly skips path tessellation (quads are instanced) and still reuses work
//! across frames: the text pipeline caches shaped text by content and font.
//!
//! Positions always come from the grid. Plain ASCII goes out in runs, one text
//! item per stretch of cells with the same color and font, laid out by the
//! monospace font whose advance is the cell width. Any other glyph is centered on
//! its own cells, so a fallback font (emoji, CJK) never shifts what follows.
//! Box-drawing and block characters are rectangles that fill the cell, so lines
//! join across rows, where font glyphs would leave gaps at line height 1.2.

use std::f32::consts::TAU;
use std::time::Instant;

use iced::advanced::renderer::{Quad, Renderer as _};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::alignment::Vertical;
use iced::font::{Style, Weight};
use iced::{Color, Font, Pixels, Point, Rectangle, Renderer, Size, border};
use myterm_core::Snapshot;
use myterm_core::alacritty_terminal::term::cell::{Cell, Flags};
use myterm_core::alacritty_terminal::vte::ansi::{self, CursorShape, NamedColor};

use super::{Look, colors};

/// One cell in logical pixels, measured from the font.
pub fn measure_cell(look: &Look) -> Size {
    <Renderer as text::Renderer>::Paragraph::with_text(text("m", look.font, look)).min_bounds()
}

/// Draw `snapshot` into `bounds`, one `cell` per grid cell. `focused`: the window has focus.
pub fn draw(
    renderer: &mut Renderer,
    bounds: Rectangle,
    cell: Size,
    snapshot: &Snapshot,
    focused: bool,
    look: &Look,
) {
    let start = Instant::now();
    let (palette, theme) = (&snapshot.colors, &look.theme);
    let named = |name| colors::resolve(ansi::Color::Named(name), palette, theme);
    let (default_bg, cursor_color) = (named(NamedColor::Background), named(NamedColor::Cursor));
    let t = stroke(cell);
    // Row, columns (two on a wide char) and shape; without focus it is always hollow.
    // A blinking cursor is hidden in the off phase of the blink.
    let cursor = snapshot.cursor;
    let cursor =
        cursor.filter(|k| k.shape != CursorShape::Hidden && (look.cursor_on || !k.blinking));
    let cursor = cursor.map(|k| {
        let under = snapshot.rows.get(k.row).and_then(|cells| cells.get(k.col));
        let wide = under.is_some_and(|c| c.flags.contains(Flags::WIDE_CHAR));
        let shape = if focused {
            k.shape
        } else {
            CursorShape::HollowBlock
        };
        (k.row, k.col..k.col + 1 + usize::from(wide), shape)
    });
    // A row's lines, boxes and text, drawn after its backgrounds so those cannot cover them.
    let mut quads: Vec<(Rectangle, Color)> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();

    for (row, cells) in snapshot.rows.iter().enumerate() {
        let y = bounds.y + row as f32 * cell.height;
        let at = |col: usize, cols: usize| {
            let x = bounds.x + col as f32 * cell.width;
            edges(x, y, x + cols as f32 * cell.width, y + cell.height)
        };
        let block = match &cursor {
            Some((r, cols, CursorShape::Block)) if *r == row => cols.clone(),
            _ => 0..0,
        };
        // Background run not drawn yet: first column and color.
        let mut bg_run: Option<(usize, Color)> = None;
        for (col, c) in cells.iter().enumerate() {
            let dim = c.flags.contains(Flags::DIM);
            let fg_of = |color| colors::foreground(color, dim, palette, theme);
            let (mut fg, mut bg) = (fg_of(c.fg), colors::resolve(c.bg, palette, theme));
            if c.flags.contains(Flags::INVERSE) {
                (fg, bg) = (bg, fg);
            }
            if block.contains(&col) {
                // The glyph takes the cell's background; a cell already in the cursor color inverts.
                let block_color = if bg == cursor_color { fg } else { cursor_color };
                (fg, bg) = (bg, block_color);
            }
            let bg = (bg != default_bg).then_some(bg);
            if bg_run.map(|(_, color)| color) != bg {
                if let Some((start, color)) = bg_run {
                    fill(renderer, at(start, col - start), color);
                }
                bg_run = bg.map(|color| (col, color));
            }

            if c.flags.contains(Flags::HIDDEN) {
                continue;
            }
            let r = at(col, 1);
            if c.flags.intersects(Flags::ALL_UNDERLINES) {
                let color = c.underline_color().map_or(fg, fg_of);
                underline(c.flags, r, t, |line| quads.push((line, color)));
            }
            if c.flags.contains(Flags::STRIKEOUT) {
                let middle = y + cell.height * 0.57 - t / 2.0;
                quads.push((edges(r.x, middle, r.x + r.width, middle + t), fg));
            }
            let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            // alacritty keeps a literal '\t' where a tab started, so copies keep the tab.
            if c.c == ' ' || c.c == '\t' || c.flags.intersects(spacer) {
                continue;
            }
            let drawn = procedural(c.c, r, t, |q, alpha| quads.push((q, fg.scale_alpha(alpha))));
            if !drawn {
                push_glyph(&mut runs, col, c, fg, font(look.font, c.flags));
            }
        }
        if let Some((start, color)) = bg_run {
            fill(renderer, at(start, cells.len() - start), color);
        }
        if let Some((_, cols, shape)) = cursor.as_ref().filter(|k| k.0 == row) {
            let k = at(cols.start, cols.len());
            let (right, bottom) = (k.x + k.width, k.y + k.height);
            match shape {
                CursorShape::Beam => fill(renderer, edges(k.x, k.y, k.x + t, bottom), cursor_color),
                CursorShape::Underline => {
                    fill(
                        renderer,
                        edges(k.x, bottom - t, right, bottom),
                        cursor_color,
                    );
                }
                CursorShape::HollowBlock => {
                    let border = border::width(t).color(cursor_color);
                    let quad = Quad {
                        bounds: k,
                        border,
                        ..Quad::default()
                    };
                    renderer.fill_quad(quad, Color::TRANSPARENT);
                }
                // Block: its cells took the cursor colors above.
                _ => {}
            }
        }
        for (r, color) in quads.drain(..) {
            fill(renderer, r, color);
        }
        for run in runs.drain(..) {
            let x = bounds.x + (run.col as f32 + run.cells as f32 / 2.0) * cell.width;
            renderer.fill_text(
                text(run.text, run.font, look),
                Point::new(x, y),
                run.fg,
                bounds,
            );
        }
    }
    let micros = start.elapsed().as_micros() as u64;
    tracing::debug!(target: "myterm::render", micros, "draw");
}

fn fill(renderer: &mut Renderer, bounds: Rectangle, color: Color) {
    let quad = Quad {
        bounds,
        ..Quad::default()
    };
    renderer.fill_quad(quad, color);
}

fn font(base: Font, flags: Flags) -> Font {
    let mut font = base;
    if flags.contains(Flags::BOLD) {
        font.weight = Weight::Bold;
    }
    if flags.contains(Flags::ITALIC) {
        font.style = Style::Italic;
    }
    font
}

/// Text centered on a point at the top of its row. Unbounded, so it never wraps, but
/// finite: the renderer scales bounds by a matrix, where 0 × ∞ would make them NaN
/// (zero width, one glyph per line).
fn text<T>(content: T, font: Font, look: &Look) -> text::Text<T> {
    text::Text {
        content,
        bounds: Size::new(f32::MAX, f32::MAX),
        size: Pixels(look.font_size),
        line_height: look.line_height.into(),
        font,
        align_x: text::Alignment::Center,
        align_y: Vertical::Top,
        shaping: text::Shaping::Auto,
        wrapping: text::Wrapping::None,
    }
}

/// One `fill_text`: `text` centered on the `cells` cells from `col`.
struct Run {
    col: usize,
    cells: usize,
    text: String,
    fg: Color,
    font: Font,
    /// Plain ASCII, which later cells with the same color and font may join.
    ascii: bool,
}

/// Adds the glyph in `c` at `col` to its row's `runs`. Plain ASCII joins the last run
/// when that is plain ASCII with the same color and font, with spaces for the blank
/// cells between; any other glyph (wide, non-ASCII, combining marks) is a run of its own.
fn push_glyph(runs: &mut Vec<Run>, col: usize, c: &Cell, fg: Color, font: Font) {
    let zerowidth = c.zerowidth().unwrap_or_default();
    let ascii = c.c.is_ascii() && zerowidth.is_empty();
    match runs.last_mut() {
        Some(run) if ascii && run.ascii && run.fg == fg && run.font == font => {
            let gap = col - run.col - run.cells;
            run.text.extend(std::iter::repeat_n(' ', gap));
            run.text.push(c.c);
            run.cells = col + 1 - run.col;
        }
        _ => {
            let mut text = String::from(c.c);
            text.extend(zerowidth);
            let cells = 1 + usize::from(c.flags.contains(Flags::WIDE_CHAR));
            runs.push(Run {
                col,
                cells,
                text,
                fg,
                font,
                ascii,
            });
        }
    }
}

/// Thickness of underlines, strikeout, cursor bars and light box lines: whole logical
/// pixels, so they stay even after snapping to the pixel grid, growing with the cell.
fn stroke(cell: Size) -> f32 {
    (cell.height / 16.0).round().max(1.0)
}

/// The underlines `flags` ask for, as lines `t` thick in the bottom `3t` of `cell`.
fn underline(flags: Flags, cell: Rectangle, t: f32, mut rect: impl FnMut(Rectangle)) {
    let (x, right, bottom) = (cell.x, cell.x + cell.width, cell.y + cell.height);
    let line = bottom - 2.0 * t;
    let mut hline = |x0: f32, x1: f32, y: f32| rect(edges(x0, y, x1, y + t));
    if flags.contains(Flags::UNDERLINE) {
        hline(x, right, line);
    }
    if flags.contains(Flags::DOUBLE_UNDERLINE) {
        hline(x, right, bottom - 3.0 * t);
        hline(x, right, bottom - t);
    }
    if flags.contains(Flags::DOTTED_UNDERLINE) {
        let dots = (cell.width / (2.0 * t)).floor().max(1.0);
        for i in 0..dots as usize {
            let dot = x + i as f32 * cell.width / dots;
            hline(dot, dot + t, line);
        }
    }
    if flags.contains(Flags::DASHED_UNDERLINE) {
        hline(x + cell.width / 4.0, right - cell.width / 4.0, line);
    }
    if flags.contains(Flags::UNDERCURL) {
        // A sine wave with one period per cell, so it runs on across cells: one quad per
        // pixel column, from the wave's top edge in that column down to its bottom edge.
        let columns = cell.width.round().max(1.0);
        let step = cell.width / columns;
        let top = |i: f32| line - t * (i / columns * TAU).sin();
        for i in 0..columns as usize {
            let (x0, a, b) = (x + i as f32 * step, top(i as f32), top(i as f32 + 1.0));
            rect(edges(x0, a.min(b), x0 + step, a.max(b) + t));
        }
    }
}

/// U+2500–U+257F as weights of the up, right, down and left arms: 0 none, 1 light,
/// 2 heavy, 3 double. Rounded corners draw square; dashes and diagonals (`.`) use the font.
const BOX: &str = concat!(
    "0101 0202 1010 2020 .... .... .... .... .... .... .... .... 0110 0210 0120 0220 ", // ─━│┃┄┅┆┇┈┉┊┋┌┍┎┏
    "0011 0012 0021 0022 1100 1200 2100 2200 1001 1002 2001 2002 1110 1210 2110 1120 ", // ┐┑┒┓└┕┖┗┘┙┚┛├┝┞┟
    "2120 2210 1220 2220 1011 1012 2011 1021 2021 2012 1022 2022 0111 0112 0211 0212 ", // ┠┡┢┣┤┥┦┧┨┩┪┫┬┭┮┯
    "0121 0122 0221 0222 1101 1102 1201 1202 2101 2102 2201 2202 1111 1112 1211 1212 ", // ┰┱┲┳┴┵┶┷┸┹┺┻┼┽┾┿
    "2111 1121 2121 2112 2211 1122 1221 2212 1222 2122 2221 2222 .... .... .... .... ", // ╀╁╂╃╄╅╆╇╈╉╊╋╌╍╎╏
    "0303 3030 0310 0130 0330 0013 0031 0033 1300 3100 3300 1003 3001 3003 1310 3130 ", // ═║╒╓╔╕╖╗╘╙╚╛╜╝╞╟
    "3330 1013 3031 3033 0313 0131 0333 1303 3101 3303 1313 3131 3333 0110 0011 1001 ", // ╠╡╢╣╤╥╦╧╨╩╪╫╬╭╮╯
    "1100 .... .... .... 0001 1000 0100 0010 0002 2000 0200 0020 0201 1020 0102 2010 ", // ╰╱╲╳╴╵╶╷╸╹╺╻╼╽╾╿
);
const _: () = assert!(BOX.len() == 128 * 5);

/// Box-drawing (U+2500–U+257F) and block (U+2580–U+259F) characters as rectangles
/// that fill `cell` exactly, so lines join the next cell. Calls `rect` with each
/// rectangle and its opacity; returns `false` for characters the font should draw.
fn procedural(c: char, cell: Rectangle, t: f32, mut rect: impl FnMut(Rectangle, f32)) -> bool {
    let i = c as usize;
    let (x0, y0, x1, y1, alpha) = match i {
        0x2500..0x2580 => {
            let digit = |arm: usize| BOX.as_bytes()[(i - 0x2500) * 5 + arm].wrapping_sub(b'0');
            let arms: [u8; 4] = std::array::from_fn(digit);
            if arms[0] > 3 {
                return false;
            }
            lines(arms, cell, t, |r| rect(r, 1.0));
            return true;
        }
        // Blocks, in eighths of the cell.
        0x2580 => (0, 0, 8, 4, 1.0),                                // ▀
        0x2581..=0x2588 => (0, 0x2588 - i, 8, 8, 1.0),              // ▁ to █: lower n/8
        0x2589..=0x258f => (0, 0, 0x2590 - i, 8, 1.0),              // ▉ to ▏: left n/8
        0x2590 => (4, 0, 8, 8, 1.0),                                // ▐
        0x2591..=0x2593 => (0, 0, 8, 8, (i - 0x2590) as f32 / 4.0), // ░ ▒ ▓
        0x2594 => (0, 0, 8, 1, 1.0),                                // ▔
        0x2595 => (7, 0, 8, 8, 1.0),                                // ▕
        0x2596..=0x259f => {
            // ▖ to ▟: upper left, upper right, lower left and lower right quadrants as bits 0–3.
            let quadrants = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][i - 0x2596];
            for q in (0..4).filter(|q| quadrants & (1 << q) != 0) {
                let (x, y) = (q % 2 * 4, q / 2 * 4);
                rect(eighths(cell, x, y, x + 4, y + 4), 1.0);
            }
            return true;
        }
        _ => return false,
    };
    rect(eighths(cell, x0, y0, x1, y1), alpha);
    true
}

/// The part of `cell` from eighth `x0` to `x1` across and `y0` to `y1` down.
fn eighths(cell: Rectangle, x0: usize, y0: usize, x1: usize, y1: usize) -> Rectangle {
    let x = |eighth: usize| cell.x + cell.width * eighth as f32 / 8.0;
    let y = |eighth: usize| cell.y + cell.height * eighth as f32 / 8.0;
    edges(x(x0), y(y0), x(x1), y(y1))
}

/// The arms of a box-drawing character, each from its cell edge to just past the
/// center. `arms`: weights of up, right, down and left, as in [`BOX`].
fn lines(arms: [u8; 4], cell: Rectangle, t: f32, mut rect: impl FnMut(Rectangle)) {
    // The arms beside each arm: left and right of up and down, up and down of left and right.
    const SIDES: [[usize; 2]; 4] = [[3, 1], [0, 2], [3, 1], [0, 2]];
    // Half widths in t: light ½, heavy 1, double 1½.
    let half = |weight: u8| f32::from(weight) / 2.0;
    let (cx, cy) = (cell.center_x(), cell.center_y());
    let (right, bottom) = (cell.x + cell.width, cell.y + cell.height);
    for (arm, &weight) in arms.iter().enumerate().filter(|(_, weight)| **weight > 0) {
        let [before, after] = SIDES[arm].map(|side| arms[side]);
        // How far past the center a stroke goes: far enough to cover the arms across it,
        // except where it must stop at a double line: a double stroke where a double arm
        // turns off on its side (╔ ╬), a single one that ends at two double lines (╤ ╟).
        let cover = half(before).max(half(after));
        let reach = |stop: bool| if stop { -0.5 } else { cover };
        let ends_at_doubles = before == 3 && after == 3 && arms[(arm + 2) % 4] == 0;
        let w = half(weight);
        let all = [
            (-w, w, reach(ends_at_doubles)),
            (-1.5, -0.5, reach(before == 3)),
            (0.5, 1.5, reach(after == 3)),
        ];
        // Light and heavy arms are the first stroke, double ones the other two.
        for &(lo, hi, reach) in if weight == 3 { &all[1..] } else { &all[..1] } {
            let (lo, hi, reach) = (lo * t, hi * t, reach * t);
            rect(match arm {
                0 => edges(cx + lo, cell.y, cx + hi, cy + reach),
                1 => edges(cx - reach, cy + lo, right, cy + hi),
                2 => edges(cx + lo, cy - reach, cx + hi, bottom),
                _ => edges(cell.x, cy + lo, cx + reach, cy + hi),
            });
        }
    }
}

/// The rectangle from `(x0, y0)` to `(x1, y1)`.
fn edges(x0: f32, y0: f32, x1: f32, y1: f32) -> Rectangle {
    Rectangle::new(Point::new(x0, y0), Size::new(x1 - x0, y1 - y0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: Font = Font::MONOSPACE;

    const CELL: Rectangle = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 8.0,
        height: 16.0,
    };

    /// The rectangles `c` draws in an 8×16 cell with 1 px lines, or `None` for the font.
    fn shapes(c: char) -> Option<Vec<(Rectangle, f32)>> {
        let mut out = Vec::new();
        procedural(c, CELL, 1.0, |r, alpha| out.push((r, alpha))).then_some(out)
    }

    fn solid(x0: f32, y0: f32, x1: f32, y1: f32) -> (Rectangle, f32) {
        (edges(x0, y0, x1, y1), 1.0)
    }

    #[test]
    fn plain_ascii_batches_into_runs() {
        let red = Color::from_rgb8(255, 0, 0);
        let mut runs = Vec::new();
        let mut push = |col, c, flags, fg| {
            let mut cell = Cell {
                c,
                flags,
                ..Cell::default()
            };
            if c == 'é' {
                cell.c = 'e';
                cell.push_zerowidth('\u{301}');
            }
            push_glyph(&mut runs, col, &cell, fg, font(FONT, flags));
        };
        // "ab d" with a blank at 2, red "e", bold "f", wide "中" (its spacer at 7 is blank),
        // "g", "e" with a combining acute, then "hi".
        let none = Flags::empty();
        for (col, c) in [(0, 'a'), (1, 'b'), (3, 'd')] {
            push(col, c, none, Color::WHITE);
        }
        push(4, 'e', none, red);
        push(5, 'f', Flags::BOLD, Color::WHITE);
        push(6, '中', Flags::WIDE_CHAR, Color::WHITE);
        for (col, c) in [(8, 'g'), (9, 'é'), (10, 'h'), (11, 'i')] {
            push(col, c, none, Color::WHITE);
        }

        let got: Vec<_> = runs
            .iter()
            .map(|r| (r.col, r.cells, r.text.as_str(), r.fg == red, r.font != FONT))
            .collect();
        let expected = [
            (0, 4, "ab d", false, false),
            (4, 1, "e", true, false),
            (5, 1, "f", false, true),
            (6, 2, "中", false, false),
            (8, 1, "g", false, false),
            (9, 1, "e\u{301}", false, false),
            (10, 2, "hi", false, false),
        ];
        assert_eq!(got, expected);
    }

    #[test]
    fn box_lines_meet_at_the_center_and_reach_the_edges() {
        // Center (4, 8); light lines are 1 thick, heavy 2.
        assert_eq!(
            shapes('─'),
            Some(vec![solid(4.0, 7.5, 8.0, 8.5), solid(0.0, 7.5, 4.0, 8.5)])
        );
        assert_eq!(
            shapes('┃'),
            Some(vec![solid(3.0, 0.0, 5.0, 8.0), solid(3.0, 8.0, 5.0, 16.0)])
        );
        // Arms overlap where they meet, so corners are square.
        assert_eq!(
            shapes('┌'),
            Some(vec![solid(3.5, 7.5, 8.0, 8.5), solid(3.5, 7.5, 4.5, 16.0)])
        );
        assert_eq!(shapes('╭'), shapes('┌'));
        // Double lines are two light ones a line apart, with an outer and an inner corner.
        assert_eq!(
            shapes('╔'),
            Some(vec![
                solid(2.5, 6.5, 8.0, 7.5),
                solid(4.5, 8.5, 8.0, 9.5),
                solid(2.5, 6.5, 3.5, 16.0),
                solid(4.5, 8.5, 5.5, 16.0),
            ])
        );
        // A single line meeting two double ones stops at the near one.
        assert_eq!(
            shapes('╤'),
            Some(vec![
                solid(3.5, 6.5, 8.0, 7.5),
                solid(3.5, 8.5, 8.0, 9.5),
                solid(3.5, 8.5, 4.5, 16.0),
                solid(0.0, 6.5, 4.5, 7.5),
                solid(0.0, 8.5, 4.5, 9.5),
            ])
        );
        // Dashes, diagonals and everything else use the font.
        for c in ['┄', '╍', '╱', '╳', 'a', '中', '◆'] {
            assert_eq!(shapes(c), None, "{c}");
        }
    }

    #[test]
    fn blocks_fill_their_part_of_the_cell() {
        assert_eq!(shapes('█'), Some(vec![solid(0.0, 0.0, 8.0, 16.0)]));
        assert_eq!(shapes('▀'), Some(vec![solid(0.0, 0.0, 8.0, 8.0)]));
        assert_eq!(shapes('▁'), Some(vec![solid(0.0, 14.0, 8.0, 16.0)]));
        assert_eq!(shapes('▊'), Some(vec![solid(0.0, 0.0, 6.0, 16.0)]));
        assert_eq!(shapes('▐'), Some(vec![solid(4.0, 0.0, 8.0, 16.0)]));
        assert_eq!(shapes('▕'), Some(vec![solid(7.0, 0.0, 8.0, 16.0)]));
        assert_eq!(shapes('▒'), Some(vec![(CELL, 0.5)]));
        assert_eq!(
            shapes('▚'),
            Some(vec![solid(0.0, 0.0, 4.0, 8.0), solid(4.0, 8.0, 8.0, 16.0)])
        );
        assert_eq!(shapes('▟').map(|r| r.len()), Some(3));
    }

    #[test]
    fn underlines_stay_in_the_bottom_of_the_cell() {
        let lines = |flags| {
            let mut out = Vec::new();
            underline(flags, CELL, 1.0, |r| out.push(r));
            out
        };
        assert_eq!(lines(Flags::UNDERLINE), [edges(0.0, 14.0, 8.0, 15.0)]);
        assert_eq!(
            lines(Flags::DOUBLE_UNDERLINE),
            [edges(0.0, 13.0, 8.0, 14.0), edges(0.0, 15.0, 8.0, 16.0)]
        );
        let dots = [0.0, 2.0, 4.0, 6.0].map(|x| edges(x, 14.0, x + 1.0, 15.0));
        assert_eq!(lines(Flags::DOTTED_UNDERLINE), dots);
        assert_eq!(
            lines(Flags::DASHED_UNDERLINE),
            [edges(2.0, 14.0, 6.0, 15.0)]
        );
        // The curl: one quad per pixel column, edge to edge, within the bottom 3 px.
        let curl = lines(Flags::UNDERCURL);
        assert_eq!(curl.len(), 8);
        for (i, r) in curl.iter().enumerate() {
            assert_eq!((r.x, r.width), (i as f32, 1.0), "{r:?}");
            assert!(r.y >= 13.0 && r.y + r.height <= 16.0, "{r:?}");
        }
        // Lines thicken with the cell, in whole pixels.
        assert_eq!(stroke(Size::new(8.4, 16.8)), 1.0);
        assert_eq!(stroke(Size::new(16.8, 33.6)), 2.0);
        assert_eq!(stroke(Size::new(4.0, 8.0)), 1.0);
    }
}
