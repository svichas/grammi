//! Key presses to the bytes terminal programs expect (xterm conventions).

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use myterm_core::alacritty_terminal::term::TermMode;

/// Bytes to send for a key press, or `None` to send nothing: Cmd shortcuts belong to the app.
pub fn encode(key: &Key, mods: Modifiers, text: Option<&str>, mode: TermMode) -> Option<Vec<u8>> {
    if mods.logo() {
        return None;
    }
    // xterm modifier parameter: 1 + Shift + 2·Alt + 4·Ctrl.
    let m = 1 + u8::from(mods.shift()) + 2 * u8::from(mods.alt()) + 4 * u8::from(mods.control());
    let cursor = |c: char| match (m, mode.contains(TermMode::APP_CURSOR)) {
        (1, true) => format!("\x1bO{c}"),
        (1, false) => format!("\x1b[{c}"),
        _ => format!("\x1b[1;{m}{c}"),
    };
    let tilde = |n: u8| match m {
        1 => format!("\x1b[{n}~"),
        _ => format!("\x1b[{n};{m}~"),
    };
    let seq = match key {
        Key::Named(Named::Enter) => "\r".into(),
        Key::Named(Named::Backspace) => "\x7f".into(),
        Key::Named(Named::Tab) if mods.shift() => "\x1b[Z".into(),
        Key::Named(Named::Tab) => "\t".into(),
        Key::Named(Named::Escape) => "\x1b".into(),
        Key::Named(Named::ArrowUp) => cursor('A'),
        Key::Named(Named::ArrowDown) => cursor('B'),
        Key::Named(Named::ArrowRight) => cursor('C'),
        Key::Named(Named::ArrowLeft) => cursor('D'),
        Key::Named(Named::Home) => cursor('H'),
        Key::Named(Named::End) => cursor('F'),
        Key::Named(Named::Delete) => tilde(3),
        Key::Named(Named::PageUp) => tilde(5),
        Key::Named(Named::PageDown) => tilde(6),
        // Ctrl+A..Z → 0x01..0x1a; Ctrl+[ \ ] → ESC, FS, GS.
        Key::Character(c)
            if mods.control()
                && matches!(
                    c.as_bytes(),
                    [b'a'..=b'z' | b'A'..=b'Z' | b'[' | b'\\' | b']']
                ) =>
        {
            return Some(vec![c.as_bytes()[0] & 0x1f]);
        }
        _ => return text.map(|t| t.as_bytes().to_vec()),
    };
    Some(seq.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::empty();

    fn named(n: Named, mods: Modifiers, mode: TermMode) -> Vec<u8> {
        encode(&Key::Named(n), mods, None, mode).unwrap()
    }

    #[test]
    fn text_is_sent_as_is() {
        let a = Key::Character("a".into());
        assert_eq!(
            encode(&a, NONE, Some("a"), TermMode::empty()),
            Some(b"a".to_vec())
        );
        let e = Key::Character("e".into());
        assert_eq!(
            encode(&e, Modifiers::ALT, Some("é"), TermMode::empty()),
            Some("é".into())
        );
    }

    #[test]
    fn special_keys() {
        let plain = |n| named(n, NONE, TermMode::empty());
        assert_eq!(plain(Named::Enter), b"\r");
        assert_eq!(plain(Named::Backspace), b"\x7f");
        assert_eq!(plain(Named::Tab), b"\t");
        assert_eq!(
            named(Named::Tab, Modifiers::SHIFT, TermMode::empty()),
            b"\x1b[Z"
        );
        assert_eq!(plain(Named::Escape), b"\x1b");
        assert_eq!(plain(Named::Delete), b"\x1b[3~");
        assert_eq!(plain(Named::PageUp), b"\x1b[5~");
        assert_eq!(
            named(Named::PageDown, Modifiers::SHIFT, TermMode::empty()),
            b"\x1b[6;2~"
        );
    }

    #[test]
    fn arrows_follow_app_cursor_mode_and_modifiers() {
        assert_eq!(named(Named::ArrowUp, NONE, TermMode::empty()), b"\x1b[A");
        assert_eq!(named(Named::ArrowUp, NONE, TermMode::APP_CURSOR), b"\x1bOA");
        assert_eq!(
            named(Named::ArrowLeft, Modifiers::SHIFT, TermMode::APP_CURSOR),
            b"\x1b[1;2D"
        );
        assert_eq!(
            named(Named::ArrowRight, Modifiers::CTRL, TermMode::empty()),
            b"\x1b[1;5C"
        );
        assert_eq!(named(Named::Home, NONE, TermMode::empty()), b"\x1b[H");
        assert_eq!(named(Named::End, NONE, TermMode::APP_CURSOR), b"\x1bOF");
    }

    #[test]
    fn ctrl_letters_are_control_codes() {
        let ctrl = |c: &str| {
            encode(
                &Key::Character(c.into()),
                Modifiers::CTRL,
                None,
                TermMode::empty(),
            )
        };
        assert_eq!(ctrl("a"), Some(vec![0x01]));
        assert_eq!(ctrl("c"), Some(vec![0x03]));
        assert_eq!(ctrl("Z"), Some(vec![0x1a]));
        assert_eq!(ctrl("["), Some(vec![0x1b]));
    }

    #[test]
    fn cmd_shortcuts_send_nothing() {
        let q = Key::Character("q".into());
        assert_eq!(
            encode(&q, Modifiers::LOGO, Some("q"), TermMode::empty()),
            None
        );
        let enter = Key::Named(Named::Enter);
        assert_eq!(
            encode(&enter, Modifiers::LOGO, Some("\r"), TermMode::empty()),
            None
        );
    }
}
