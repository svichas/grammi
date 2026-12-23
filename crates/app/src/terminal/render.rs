//! Drawing a [`grammi_core::Snapshot`].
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
//! Box-drawing, block and Powerline arrow characters are rectangles that fill the cell,
//! so they join across rows, where font glyphs would leave gaps at line height 1.2.

use std::f32::consts::TAU;
use std::time::Instant;

use grammi_core::alacritty_terminal::index::{Column, Point as GridPoint};
use grammi_core::alacritty_terminal::term::cell::{Cell, Flags};
use grammi_core::alacritty_terminal::term::viewport_to_point;
use grammi_core::alacritty_terminal::vte::ansi::{self, CursorShape, NamedColor};
use iced::advanced::renderer::{Quad, Renderer as _};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::alignment::Vertical;
use iced::font::{Style, Weight};
use iced::{Color, Font, Pixels, Point, Rectangle, Renderer, Size, border};

use super::input::Grid;
use super::{Look, View, colors, link};

/// One cell in logical pixels, measured from the font. The height is rounded to whole
/// physical pixels so every row looks the same; the width stays the font's advance,
/// which ASCII runs rely on.
pub fn measure_cell(look: &Look, scale: f32) -> Size {
    let m = <Renderer as text::Renderer>::Paragraph::with_text(text("m", look.font, look));
    let size = m.min_bounds();
    Size::new(size.width, snap(size.height, scale).max(1.0 / scale))
}

/// Draw `view` over all of `bounds`, one `cell` per grid cell.
pub fn draw(renderer: &mut Renderer, view: &View<'_>, bounds: Rectangle, cell: Size) {
    let start = Instant::now();
    let (snapshot, theme) = (view.snapshot, &view.look.theme);
    let named = |name| colors::resolve(ansi::Color::Named(name), &snapshot.colors, theme);
    let background = named(NamedColor::Background);
    fill(renderer, bounds, background);

    let grid = view.grid(bounds, cell);
    let height = snapshot.rows.len() as f32 * cell.height;
    if grid.up > 0.0 {
        // The first line and the one below the view stick out of the text area.
        let area = Rectangle {
            y: grid.origin.y,
            height,
            ..bounds
        };
        renderer.with_layer(area, |renderer| rows(renderer, view, bounds, grid));
    } else {
        rows(renderer, view, bounds, grid);
    }

    let offset = snapshot.display_offset as f32 - view.up;
    if offset > 0.0 {
        let (top, long) = thumb(offset, snapshot.rows.len(), snapshot.history_size, height);
        let quad = Quad {
            bounds: Rectangle {
                x: bounds.x + bounds.width - THUMB - 2.0,
                y: grid.origin.y + top,
                width: THUMB,
                height: long,
            },
            border: border::rounded(THUMB / 2.0),
            ..Quad::default()
        };
        let color = named(NamedColor::Foreground).scale_alpha(0.35);
        renderer.fill_quad(quad, color);
    }
    if view.shade > 0.0 {
        // In a layer of its own: within one, text is drawn over every quad.
        let shade = background.scale_alpha(0.35 * view.shade);
        renderer.with_layer(bounds, |renderer| fill(renderer, bounds, shade));
    }
    let micros = start.elapsed().as_micros() as u64;
    tracing::debug!(target: "grammi::render", micros, "draw");
}

/// Width of the mark that shows where a scrolled-back view is.
const THUMB: f32 = 4.0;

/// Top and height of the scroll mark in a track `height` long, for a view of `rows` lines
/// that is `offset` lines up from the bottom of `history` more.
fn thumb(offset: f32, rows: usize, history: usize, height: f32) -> (f32, f32) {
    let (rows, history) = (rows as f32, history as f32);
    // Tall enough to see however long the scrollback is.
    let long = (height * rows / (rows + history)).max(24.0).min(height);
    ((height - long) * (1.0 - offset / history), long)
}

/// The lines of `view`. Cell edges and lines land on whole physical pixels, so they are sharp
/// and neighbors share edges without seams.
fn rows(renderer: &mut Renderer, view: &View<'_>, bounds: Rectangle, grid: Grid) {
    let (snapshot, look, scale, cell) = (view.snapshot, view.look, view.scale, grid.cell);
    let (left, top) = (grid.origin.x, grid.origin.y - grid.up);
    let (palette, theme) = (&snapshot.colors, &look.theme);
    let named = |name| colors::resolve(ansi::Color::Named(name), palette, theme);
    let (default_bg, cursor_color) = (named(NamedColor::Background), named(NamedColor::Cursor));
    let (t, px) = (stroke(look.font_size, scale), 1.0 / scale);
    // shortcut: each column edge snaps on its own, so a cell can be one physical pixel
    // narrower than the next. Move to one integer cell width, and place glyphs per cell,
    // if backgrounds stop lining up with the text.
    let x = |col: usize| snap(left + col as f32 * cell.width, scale);
    // Row, columns (two on a wide char) and shape; without focus it is always hollow.
    // A blinking cursor is hidden in the off phase of the blink.
    let cursor = snapshot.cursor;
    let cursor =
        cursor.filter(|k| k.shape != CursorShape::Hidden && (look.cursor_on || !k.blinking));
    let cursor = cursor.map(|k| {
        let under = snapshot.rows.get(k.row).and_then(|cells| cells.get(k.col));
        let wide = under.is_some_and(|c| c.flags.contains(Flags::WIDE_CHAR));
        let shape = if view.focused {
            k.shape
        } else {
            CursorShape::HollowBlock
        };
        (k.row, k.col..k.col + 1 + usize::from(wide), shape)
    });
    // A row's lines, boxes and text, drawn after its backgrounds so those cannot cover them.
    let mut quads: Vec<(Rectangle, Color)> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();

    let below = (grid.up > 0.0).then_some(&snapshot.below);
    for (row, cells) in snapshot.rows.iter().chain(below).enumerate() {
        let y = snap(top + row as f32 * cell.height, scale);
        if view.failed.contains(&row) {
            // In the left padding, beside the prompt, so it does not cover the glyph.
            let red = named(NamedColor::Red);
            let height = cell.height * 0.55;
            quads.push((
                Rectangle {
                    x: (left - 8.0).max(bounds.x),
                    y: y + (cell.height - height) / 2.0,
                    width: 3.0,
                    height,
                },
                red,
            ));
        }
        let at = |col: usize, cols: usize| edges(x(col), y, x(col + cols), y + cell.height);
        let block = match &cursor {
            Some((r, cols, CursorShape::Block)) if *r == row => cols.clone(),
            _ => 0..0,
        };
        let selected = |col: usize| {
            snapshot.selection.is_some_and(|range| {
                let point =
                    viewport_to_point(snapshot.display_offset, GridPoint::new(row, Column(col)));
                range.contains(point)
            })
        };
        // Background run not drawn yet: first column and color.
        let mut bg_run: Option<(usize, Color)> = None;
        for (col, c) in cells.iter().enumerate() {
            let dim = c.flags.contains(Flags::DIM);
            let fg_of = |color| colors::foreground(color, dim, palette, theme);
            let (mut fg, mut bg) = (fg_of(c.fg), colors::resolve(c.bg, palette, theme));
            if c.flags.contains(Flags::INVERSE) || selected(col) {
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
                underline(c.flags, r, t, px, |line| quads.push((line, color)));
            } else if link::at(cells, col).is_some() {
                underline(Flags::UNDERLINE, r, t, px, |line| quads.push((line, fg)));
            }
            if c.flags.contains(Flags::STRIKEOUT) {
                let middle = snap(y + cell.height * 0.57 - t / 2.0, scale);
                quads.push((edges(r.x, middle, r.x + r.width, middle + t), fg));
            }
            let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            // alacritty keeps a literal '\t' where a tab started, so copies keep the tab.
            if c.c == ' ' || c.c == '\t' || c.flags.intersects(spacer) {
                continue;
            }
            let drawn = procedural(c.c, r, t, px, |q, a| quads.push((q, fg.scale_alpha(a))));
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
            // Unsnapped: glyphs sit where the font's advances put them, on the exact grid.
            let x = left + (run.col as f32 + run.cells as f32 / 2.0) * cell.width;
            renderer.fill_text(
                text(run.text, run.font, look),
                Point::new(x, y),
                run.fg,
                bounds,
            );
        }
        // `snapshot.cursor`, not the blinking one: the pill must not blink with it.
        let line = snapshot.cursor.filter(|k| k.row == row);
        if let (Some(pill), Some(line)) = (&view.pill, line) {
            // One cell of padding each side.
            // shortcut: counts chars as cells; measure the text if wide branch names overflow.
            let n = pill.label.chars().count() + 2;
            // Only over blank cells, with one more blank before it: typed text and the cursor
            // hide the pill.
            let from = cells
                .len()
                .checked_sub(n + 1)
                .filter(|&from| line.col < from);
            if from.is_some_and(|from| cells[from..].iter().all(|c| c.c == ' ')) {
                let (start, inset) = (x(cells.len() - n), cell.height * 0.08);
                let height = cell.height - 2.0 * inset;
                let quad = Quad {
                    bounds: Rectangle::new(
                        Point::new(start, y + inset),
                        Size::new(x(cells.len()) - start, height),
                    ),
                    border: border::rounded(height / 2.0),
                    ..Quad::default()
                };
                renderer.fill_quad(quad, pill.fill);
                let middle = left + (cells.len() as f32 - n as f32 / 2.0) * cell.width;
                renderer.fill_text(
                    text(pill.label.clone(), look.font, look),
                    Point::new(middle, y),
                    pill.ink,
                    bounds,
                );
            }
        }
    }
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

/// Thickness of underlines, strikeout, cursor bars and light box lines: about 1/20 em, the
/// underline of JetBrains Mono, Menlo and SF Mono, in whole physical pixels so lines are even.
fn stroke(font_size: f32, scale: f32) -> f32 {
    (font_size * scale / 20.0).round().max(1.0) / scale
}

/// `v` moved to the nearest physical pixel edge.
pub fn snap(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}

/// The underlines `flags` ask for, as lines `t` thick in the bottom `3t` of `cell`.
/// `px`: one physical pixel.
fn underline(flags: Flags, cell: Rectangle, t: f32, px: f32, mut rect: impl FnMut(Rectangle)) {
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
        let columns = (cell.width / px).round().max(1.0);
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

/// Box-drawing (U+2500–U+257F), block (U+2580–U+259F) and Powerline arrow (U+E0B0–U+E0B3)
/// characters as rectangles that fill `cell` exactly, so they join the next cell, where font
/// glyphs would leave gaps or overhang at line height 1.2. Calls `rect` with each rectangle
/// and its opacity; returns `false` for characters the font should draw. `px`: one physical pixel.
fn procedural(
    c: char,
    cell: Rectangle,
    t: f32,
    px: f32,
    mut rect: impl FnMut(Rectangle, f32),
) -> bool {
    let i = c as usize;
    let (x0, y0, x1, y1, alpha) = match i {
        0xe0b0..=0xe0b3 => {
            powerline(i, cell, t, px, &mut rect);
            return true;
        }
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

/// Powerline's solid (U+E0B0, U+E0B2) and thin (U+E0B1, U+E0B3) arrows pointing right and
/// left, from the cell's corners to the middle of its other side, one pixel row at a time.
fn powerline(i: usize, cell: Rectangle, t: f32, px: f32, rect: &mut impl FnMut(Rectangle, f32)) {
    let (left, right) = (cell.x, cell.x + cell.width);
    let rows = (cell.height / px).round();
    // How far a slanted line `t` thick reaches across one row.
    let across = t * (1.0 + (2.0 * cell.width / cell.height).powi(2)).sqrt();
    for row in 0..rows as usize {
        // The arrow's width at the middle of the row: zero at the corners, the cell at its middle.
        let w = cell.width * (1.0 - ((row as f32 + 0.5) / rows * 2.0 - 1.0).abs());
        let (x0, x1) = match i {
            0xe0b0 => (left, left + w),
            0xe0b1 => (left + w - across, left + w),
            0xe0b2 => (right - w, right),
            _ => (right - w, right - w + across),
        };
        coverage(
            x0.max(left),
            x1.min(right),
            cell.y + row as f32 * px,
            px,
            rect,
        );
    }
}

/// Fills `x0..x1` of the pixel row at `y`: whole pixels solid, and the pixels at the ends by
/// the share of them covered, so slanted edges come out smooth.
fn coverage(x0: f32, x1: f32, y: f32, px: f32, rect: &mut impl FnMut(Rectangle, f32)) {
    if x1 <= x0 {
        return;
    }
    let row = |x0, x1| edges(x0, y, x1, y + px);
    let (a, b) = ((x0 / px).ceil() * px, (x1 / px).floor() * px);
    if a > b {
        // Both ends in one pixel.
        return rect(row(b, a), (x1 - x0) / px);
    }
    if a > x0 {
        rect(row(a - px, a), (a - x0) / px);
    }
    if b > a {
        rect(row(a, b), 1.0);
    }
    if x1 > b {
        rect(row(b, b + px), (x1 - b) / px);
    }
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
        procedural(c, CELL, 1.0, 1.0, |r, alpha| out.push((r, alpha))).then_some(out)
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
        for c in ['┄', '╍', '╱', '╳', 'a', '中', '◆', '\u{e0b4}'] {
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
            underline(flags, CELL, 1.0, 1.0, |r| out.push(r));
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
    }

    #[test]
    fn lines_are_whole_physical_pixels() {
        // 14 pt: one pixel at 1x and at 2x; then thicker with the size, never under a pixel.
        assert_eq!(stroke(14.0, 1.0), 1.0);
        assert_eq!(stroke(14.0, 2.0), 0.5);
        assert_eq!(stroke(28.0, 2.0), 1.5);
        assert_eq!(stroke(30.0, 1.0), 2.0);
        assert_eq!(stroke(6.0, 2.0), 0.5);
        // Edges go to the nearest physical pixel: 16.8 rounds to 17 at 1x and 2x, 8.4 to
        // 8.5 at 2x.
        assert_eq!(snap(16.8, 1.0), 17.0);
        assert_eq!(snap(16.8, 2.0), 17.0);
        assert_eq!(snap(8.4, 2.0), 8.5);
        assert_eq!(snap(25.2, 2.0), 25.0);
        // At 2x the curl gets a quad per physical pixel column.
        let mut curl = Vec::new();
        underline(Flags::UNDERCURL, CELL, 0.5, 0.5, |r| curl.push(r));
        assert_eq!(curl.len(), 16);
    }

    #[test]
    fn the_scroll_mark_runs_from_the_bottom_to_the_top() {
        // 25 lines on screen and 75 above them: a quarter of the track.
        assert_eq!(thumb(75.0, 25, 75, 400.0), (0.0, 100.0));
        assert_eq!(thumb(37.5, 25, 75, 400.0), (150.0, 100.0));
        assert_eq!(thumb(0.0, 25, 75, 400.0), (300.0, 100.0));
        // Never too short to see, and it still reaches the top.
        assert_eq!(thumb(10_000.0, 25, 10_000, 400.0), (0.0, 24.0));
    }

    #[test]
    fn coverage_shades_partly_covered_pixels() {
        let spans = |x0, x1, px| {
            let mut out = Vec::new();
            coverage(x0, x1, 0.0, px, &mut |r: Rectangle, a| {
                out.push((r.x, r.width, a))
            });
            out
        };
        assert_eq!(
            spans(0.25, 2.5, 1.0),
            [(0.0, 1.0, 0.75), (1.0, 1.0, 1.0), (2.0, 1.0, 0.5)]
        );
        assert_eq!(spans(1.0, 3.0, 1.0), [(1.0, 2.0, 1.0)]);
        assert_eq!(spans(0.25, 0.75, 1.0), [(0.0, 1.0, 0.5)]);
        assert_eq!(spans(0.25, 1.0, 0.5), [(0.0, 0.5, 0.5), (0.5, 0.5, 1.0)]);
        assert_eq!(spans(2.0, 2.0, 1.0), []);
    }

    #[test]
    fn powerline_arrows_fill_their_cell() {
        let (solid, thin) = (shapes('\u{e0b0}').unwrap(), shapes('\u{e0b1}').unwrap());
        let in_row = |shapes: &[(Rectangle, f32)], row| -> Vec<(f32, f32)> {
            let spans = shapes.iter().filter(|(r, _)| r.y == row as f32);
            spans.map(|(r, _)| (r.x, r.x + r.width)).collect()
        };
        for row in 0..16 {
            // Each pixel row of the solid arrow starts at the left edge; the thin one ends
            // where the solid one does, along its slanted edge.
            let start = in_row(&solid, row)
                .iter()
                .map(|s| s.0)
                .fold(f32::MAX, f32::min);
            assert_eq!(start, 0.0, "row {row}");
            let end = |shapes| in_row(shapes, row).iter().map(|s| s.1).fold(0.0, f32::max);
            assert_eq!(end(&thin), end(&solid), "row {row}");
        }
        let area = |shapes: &[(Rectangle, f32)]| -> f32 {
            shapes.iter().map(|(r, a)| r.width * r.height * a).sum()
        };
        // Half the cell, like a triangle, all of it inside the cell.
        assert_eq!(area(&solid), 64.0);
        assert!(
            solid
                .iter()
                .all(|(r, _)| r.x >= 0.0 && r.x + r.width <= 8.0)
        );
        assert!(area(&thin) > 16.0 && area(&thin) < 24.0, "{}", area(&thin));
        // Left-pointing arrows mirror the right-pointing ones.
        let spans = |c, flip: bool| {
            let mut out: Vec<[i32; 4]> = (shapes(c).unwrap().iter())
                .map(|(r, a)| {
                    let x = if flip { 8.0 - r.x - r.width } else { r.x };
                    [x, r.y, r.width, *a].map(|v| (v * 1000.0).round() as i32)
                })
                .collect();
            out.sort();
            out
        };
        assert_eq!(spans('\u{e0b0}', true), spans('\u{e0b2}', false));
        assert_eq!(spans('\u{e0b1}', true), spans('\u{e0b3}', false));
    }
}
