//! Mouse reports for programs that turn on mouse tracking (xterm modes 1000, 1002, 1003),
//! in SGR (1006), UTF-8 (1005) or the original X10 encoding.

use grammi_core::alacritty_terminal::term::TermMode;
use iced::keyboard::Modifiers;
use iced::{Point, Size};

/// Report `button` (0 left, 1 middle, 2 right, 3 none, plus 32 for motion; 64–67 wheel up, down,
/// left, right) at viewport `(column, row)`. `pressed` is false for a release. `None` when the
/// encoding can't hold the position (X10 stops at 223, UTF-8 at 2015).
pub fn encode(
    button: u8,
    mods: Modifiers,
    (col, row): (usize, usize),
    pressed: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let mods =
        4 * u8::from(mods.shift()) + 8 * u8::from(mods.alt()) + 16 * u8::from(mods.control());
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        let report = format!("\x1b[<{};{};{}{end}", button + mods, col + 1, row + 1);
        return Some(report.into_bytes());
    }
    // A release doesn't say which button. Values are offset by 32; positions start at 1.
    let button = if pressed { button } else { 3 };
    let mut bytes = vec![0x1b, b'[', b'M', 32 + button + mods];
    for value in [col + 33, row + 33] {
        if mode.contains(TermMode::UTF8_MOUSE) {
            let c = char::from_u32(value.try_into().ok()?).filter(|c| c.len_utf8() <= 2)?;
            bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            bytes.push(value.try_into().ok()?);
        }
    }
    Some(bytes)
}

/// The viewport `(column, row)` at `position`, for a grid of `cols` × `rows` cells of size
/// `cell` whose top left is `origin`; clamped to the grid.
pub fn cell_at(
    position: Point,
    origin: Point,
    cell: Size,
    cols: usize,
    rows: usize,
) -> (usize, usize) {
    // `as` saturates: left of or above the grid is column or row 0.
    let col = ((position.x - origin.x) / cell.width) as usize;
    let row = ((position.y - origin.y) / cell.height) as usize;
    (
        col.min(cols.saturating_sub(1)),
        row.min(rows.saturating_sub(1)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::empty();
    const X10: TermMode = TermMode::MOUSE_REPORT_CLICK;
    const SGR: TermMode = TermMode::MOUSE_REPORT_CLICK.union(TermMode::SGR_MOUSE);
    const UTF8: TermMode = TermMode::MOUSE_REPORT_CLICK.union(TermMode::UTF8_MOUSE);

    fn report(
        button: u8,
        mods: Modifiers,
        cell: (usize, usize),
        pressed: bool,
        mode: TermMode,
    ) -> Vec<u8> {
        encode(button, mods, cell, pressed, mode).unwrap()
    }

    #[test]
    fn sgr() {
        assert_eq!(report(0, NONE, (0, 0), true, SGR), b"\x1b[<0;1;1M");
        assert_eq!(report(2, NONE, (9, 4), false, SGR), b"\x1b[<2;10;5m");
        assert_eq!(report(32, NONE, (300, 70), true, SGR), b"\x1b[<32;301;71M"); // left drag
        assert_eq!(report(35, NONE, (1, 2), true, SGR), b"\x1b[<35;2;3M"); // motion, no button
        assert_eq!(report(65, NONE, (1, 2), true, SGR), b"\x1b[<65;2;3M"); // wheel down
        let all = Modifiers::SHIFT | Modifiers::ALT | Modifiers::CTRL;
        assert_eq!(report(1, all, (0, 0), true, SGR), b"\x1b[<29;1;1M");
        assert_eq!(
            report(64, Modifiers::CTRL, (0, 0), true, SGR),
            b"\x1b[<80;1;1M"
        );
    }

    #[test]
    fn x10() {
        assert_eq!(report(0, NONE, (0, 0), true, X10), b"\x1b[M\x20\x21\x21");
        // A release is button 3, whichever was pressed.
        assert_eq!(report(2, NONE, (9, 4), false, X10), b"\x1b[M\x23\x2a\x25");
        assert_eq!(
            report(33, Modifiers::ALT, (1, 1), true, X10),
            b"\x1b[M\x49\x22\x22"
        );
        assert_eq!(report(64, NONE, (0, 0), true, X10), b"\x1b[M\x60\x21\x21");
        assert_eq!(report(0, NONE, (222, 0), true, X10), b"\x1b[M\x20\xff\x21");
        assert_eq!(encode(0, NONE, (223, 0), true, X10), None);
    }

    #[test]
    fn utf8() {
        // Below 95 it matches X10; above, positions are UTF-8 characters.
        assert_eq!(report(0, NONE, (0, 0), true, UTF8), b"\x1b[M\x20\x21\x21");
        assert_eq!(
            report(0, NONE, (95, 3), false, UTF8),
            "\x1b[M\x23\u{80}\x24".as_bytes()
        );
        assert_eq!(
            report(0, Modifiers::CTRL, (2014, 0), true, UTF8),
            "\x1b[M\x30\u{7ff}\x21".as_bytes()
        );
        assert_eq!(encode(0, NONE, (2015, 0), true, UTF8), None);
    }

    #[test]
    fn cells_are_clamped_to_the_grid() {
        let (origin, cell) = (Point::new(12.0, 40.0), Size::new(8.0, 16.0));
        let at = |x, y| cell_at(Point::new(x, y), origin, cell, 80, 24);
        assert_eq!(at(12.0, 40.0), (0, 0));
        assert_eq!(at(27.9, 71.9), (1, 1));
        assert_eq!(at(28.0, 72.0), (2, 2));
        assert_eq!(at(0.0, 0.0), (0, 0));
        assert_eq!(at(5000.0, 5000.0), (79, 23));
        assert_eq!(cell_at(Point::ORIGIN, origin, cell, 0, 0), (0, 0));
    }
}
