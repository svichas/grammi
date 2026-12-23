//! Key presses to the bytes terminal programs expect (xterm conventions).

use grammi_core::alacritty_terminal::term::TermMode;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Location, Modifiers};

/// Bytes to send for a key press, or `None` to send nothing: Cmd shortcuts belong to the app.
///
/// `key` is iced's `key`: on macOS it has no modifier applied, not even Shift. `text` is what
/// the key types with every modifier. `meta`: the Option key held counts as Meta, so a key that
/// types sends Esc and its own character instead of the Option one (Option+b: `ESC b`, not ∫).
pub fn encode(
    key: &Key,
    location: Location,
    mods: Modifiers,
    text: Option<&str>,
    meta: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    // Ctrl+Tab too: it switches tabs, and programs cannot tell it from Tab.
    if mods.logo() || (mods.control() && *key == Key::Named(Named::Tab)) {
        return None;
    }
    // Application keypad: the numpad sends `ESC O` and a letter instead of what it types.
    if location == Location::Numpad && mode.contains(TermMode::APP_KEYPAD) {
        let app = match key {
            Key::Named(Named::Enter) => Some(b'M'),
            Key::Character(c) => (c.chars().next())
                .and_then(|c| "0123456789.-,+*/=".find(c))
                .map(|i| b"pqrstuvwxynmlkjoX"[i]),
            _ => None,
        };
        if let Some(c) = app {
            return Some(vec![0x1b, b'O', c]);
        }
    }
    // xterm modifier parameter: 1 + Shift + 2·Alt + 4·Ctrl.
    let m = 1 + u8::from(mods.shift()) + 2 * u8::from(mods.alt()) + 4 * u8::from(mods.control());
    // Unmodified: `ESC O c` (SS3) or `ESC [ c`; modified: `ESC [ 1 ; m c`.
    let letter = |c: char, ss3: bool| match (m, ss3) {
        (1, true) => format!("\x1bO{c}"),
        (1, false) => format!("\x1b[{c}"),
        _ => format!("\x1b[1;{m}{c}"),
    };
    let cursor = |c| letter(c, mode.contains(TermMode::APP_CURSOR));
    let tilde = |n: u8| match m {
        1 => format!("\x1b[{n}~"),
        _ => format!("\x1b[{n};{m}~"),
    };
    let seq = match key {
        Key::Named(Named::ArrowUp) => cursor('A'),
        Key::Named(Named::ArrowDown) => cursor('B'),
        Key::Named(Named::ArrowRight) => cursor('C'),
        Key::Named(Named::ArrowLeft) => cursor('D'),
        Key::Named(Named::Home) => cursor('H'),
        Key::Named(Named::End) => cursor('F'),
        Key::Named(Named::F1) => letter('P', true),
        Key::Named(Named::F2) => letter('Q', true),
        Key::Named(Named::F3) => letter('R', true),
        Key::Named(Named::F4) => letter('S', true),
        Key::Named(Named::Insert) => tilde(2),
        Key::Named(Named::Delete) => tilde(3),
        Key::Named(Named::PageUp) => tilde(5),
        Key::Named(Named::PageDown) => tilde(6),
        Key::Named(Named::F5) => tilde(15),
        Key::Named(Named::F6) => tilde(17),
        Key::Named(Named::F7) => tilde(18),
        Key::Named(Named::F8) => tilde(19),
        Key::Named(Named::F9) => tilde(20),
        Key::Named(Named::F10) => tilde(21),
        Key::Named(Named::F11) => tilde(23),
        Key::Named(Named::F12) => tilde(24),
        Key::Named(Named::Tab) if mods.shift() => "\x1b[Z".into(),
        _ => return typed(key, mods, text, meta),
    };
    Some(seq.into_bytes())
}

/// Keys that type something: Enter, Tab, Esc, Backspace, Space and characters.
fn typed(key: &Key, mods: Modifiers, text: Option<&str>, meta: bool) -> Option<Vec<u8>> {
    let mut bytes = match key {
        Key::Named(Named::Enter) => vec![b'\r'],
        Key::Named(Named::Tab) => vec![b'\t'],
        Key::Named(Named::Escape) => vec![0x1b],
        Key::Named(Named::Backspace) if mods.control() => vec![0x08],
        Key::Named(Named::Backspace) => vec![0x7f],
        Key::Named(Named::Space) | Key::Character(_) => {
            let c = match key {
                Key::Character(c) if mods.shift() => shifted(c),
                Key::Character(c) => c.to_string(),
                _ => " ".into(),
            };
            match control(&c).filter(|_| mods.control()) {
                Some(code) => vec![code],
                None if meta => c.into_bytes(),
                None => text?.into(),
            }
        }
        _ => text?.into(),
    };
    if meta {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}

/// Ctrl+key in caret notation: `@`, letters, `[ \ ] ^ _` are 0x00–0x1f; Space is NUL, `/` is 0x1f.
fn control(c: &str) -> Option<u8> {
    match c.as_bytes() {
        [b' '] => Some(0),
        [b'/'] => Some(0x1f),
        [c @ (b'@'..=b'_' | b'a'..=b'z')] => Some(c & 0x1f),
        _ => None,
    }
}

/// `key` with Shift applied.
fn shifted(key: &str) -> String {
    // shortcut: digits and punctuation shift as on a US layout; ask the keyboard layout
    // (UCKeyTranslate with Shift) when another layout needs Meta or Ctrl with a shifted symbol.
    match "`1234567890-=[]\\;',./".find(key) {
        Some(i) if key.len() == 1 => "~!@#$%^&*()_+{}|:\"<>?"[i..=i].into(),
        _ => key.to_uppercase(),
    }
}

/// Bytes for a named key pressed alone (the script's `key` directive).
pub fn encode_named(key: Named, mode: TermMode) -> Option<Vec<u8>> {
    let (key, at) = (Key::Named(key), Location::Standard);
    encode(&key, at, Modifiers::empty(), None, false, mode)
}

/// What the wheel sends outside mouse reporting for `lines` up (negative: down): arrow keys on
/// the alternate screen with alternate scroll on, which is how less and man scroll. `None`
/// means scroll the scrollback instead.
pub fn alternate_scroll(lines: i32, mode: TermMode) -> Option<Vec<u8>> {
    if !mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        return None;
    }
    let arrow = if lines > 0 {
        Named::ArrowUp
    } else {
        Named::ArrowDown
    };
    Some(encode_named(arrow, mode)?.repeat(lines.unsigned_abs() as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::empty();
    const NORMAL: TermMode = TermMode::empty();

    fn named(n: Named, mods: Modifiers, mode: TermMode) -> Vec<u8> {
        encode(&Key::Named(n), Location::Standard, mods, None, false, mode).unwrap()
    }

    /// A character key: `key` as iced gives it (no modifiers applied), and the typed `text`.
    fn chr(key: &str, mods: Modifiers, text: Option<&str>, meta: bool) -> Option<Vec<u8>> {
        let key = Key::Character(key.into());
        encode(&key, Location::Standard, mods, text, meta, NORMAL)
    }

    fn numpad(key: Key, text: &str, mode: TermMode) -> Vec<u8> {
        encode(&key, Location::Numpad, NONE, Some(text), false, mode).unwrap()
    }

    #[test]
    fn text_is_sent_as_is() {
        assert_eq!(chr("a", NONE, Some("a"), false), Some(b"a".to_vec()));
        assert_eq!(
            chr("a", Modifiers::SHIFT, Some("A"), false),
            Some(b"A".to_vec())
        );
        assert_eq!(chr("e", Modifiers::ALT, Some("é"), false), Some("é".into()));
    }

    #[test]
    fn special_keys() {
        let plain = |n| named(n, NONE, NORMAL);
        assert_eq!(plain(Named::Enter), b"\r");
        assert_eq!(plain(Named::Backspace), b"\x7f");
        assert_eq!(named(Named::Backspace, Modifiers::CTRL, NORMAL), b"\x08");
        assert_eq!(plain(Named::Tab), b"\t");
        assert_eq!(named(Named::Tab, Modifiers::SHIFT, NORMAL), b"\x1b[Z");
        assert_eq!(plain(Named::Escape), b"\x1b");
        assert_eq!(plain(Named::Insert), b"\x1b[2~");
        assert_eq!(plain(Named::Delete), b"\x1b[3~");
        assert_eq!(plain(Named::PageUp), b"\x1b[5~");
        assert_eq!(
            named(Named::PageDown, Modifiers::SHIFT, NORMAL),
            b"\x1b[6;2~"
        );
    }

    #[test]
    fn function_keys_with_modifiers() {
        let f = |n, mods| named(n, mods, NORMAL);
        assert_eq!(f(Named::F1, NONE), b"\x1bOP");
        assert_eq!(f(Named::F4, NONE), b"\x1bOS");
        assert_eq!(f(Named::F1, Modifiers::SHIFT), b"\x1b[1;2P");
        assert_eq!(f(Named::F4, Modifiers::CTRL), b"\x1b[1;5S");
        assert_eq!(f(Named::F5, NONE), b"\x1b[15~");
        assert_eq!(f(Named::F6, Modifiers::ALT), b"\x1b[17;3~");
        assert_eq!(f(Named::F10, NONE), b"\x1b[21~");
        assert_eq!(f(Named::F11, NONE), b"\x1b[23~");
        assert_eq!(
            f(Named::F12, Modifiers::CTRL | Modifiers::SHIFT),
            b"\x1b[24;6~"
        );
        // SS3 whatever the cursor mode.
        assert_eq!(named(Named::F2, NONE, TermMode::APP_CURSOR), b"\x1bOQ");
    }

    #[test]
    fn arrows_follow_app_cursor_mode_and_modifiers() {
        assert_eq!(named(Named::ArrowUp, NONE, NORMAL), b"\x1b[A");
        assert_eq!(named(Named::ArrowUp, NONE, TermMode::APP_CURSOR), b"\x1bOA");
        assert_eq!(
            named(Named::ArrowLeft, Modifiers::SHIFT, TermMode::APP_CURSOR),
            b"\x1b[1;2D"
        );
        assert_eq!(
            named(Named::ArrowRight, Modifiers::CTRL, NORMAL),
            b"\x1b[1;5C"
        );
        assert_eq!(named(Named::Home, NONE, NORMAL), b"\x1b[H");
        assert_eq!(named(Named::End, NONE, TermMode::APP_CURSOR), b"\x1bOF");
    }

    #[test]
    fn keypad_application_mode() {
        let app = TermMode::APP_KEYPAD;
        let key = |c: &str| Key::Character(c.into());
        assert_eq!(numpad(key("0"), "0", app), b"\x1bOp");
        assert_eq!(numpad(key("1"), "1", app), b"\x1bOq");
        assert_eq!(numpad(key("9"), "9", app), b"\x1bOy");
        assert_eq!(numpad(key("."), ".", app), b"\x1bOn");
        assert_eq!(numpad(key("-"), "-", app), b"\x1bOm");
        assert_eq!(numpad(key("+"), "+", app), b"\x1bOk");
        assert_eq!(numpad(key("*"), "*", app), b"\x1bOj");
        assert_eq!(numpad(key("/"), "/", app), b"\x1bOo");
        assert_eq!(numpad(key("="), "=", app), b"\x1bOX");
        assert_eq!(numpad(Key::Named(Named::Enter), "\r", app), b"\x1bOM");
        // Numeric keypad mode, and the main keys in application mode, type as usual.
        assert_eq!(numpad(key("1"), "1", NORMAL), b"1");
        assert_eq!(numpad(Key::Named(Named::Enter), "\r", NORMAL), b"\r");
        let main_row = encode(&key("1"), Location::Standard, NONE, Some("1"), false, app);
        assert_eq!(main_row, Some(b"1".to_vec()));
        assert_eq!(named(Named::Enter, NONE, app), b"\r");
    }

    #[test]
    fn ctrl_letters_and_symbols_are_control_codes() {
        let ctrl = |c, shift: bool| {
            let mods = Modifiers::CTRL | if shift { Modifiers::SHIFT } else { NONE };
            chr(c, mods, None, false)
        };
        assert_eq!(ctrl("a", false), Some(vec![0x01]));
        assert_eq!(ctrl("c", false), Some(vec![0x03]));
        assert_eq!(ctrl("z", true), Some(vec![0x1a]));
        assert_eq!(ctrl("[", false), Some(vec![0x1b]));
        assert_eq!(ctrl("\\", false), Some(vec![0x1c]));
        assert_eq!(ctrl("]", false), Some(vec![0x1d]));
        assert_eq!(ctrl("2", true), Some(vec![0x00])); // Ctrl+@
        assert_eq!(ctrl("/", false), Some(vec![0x1f]));
        assert_eq!(ctrl("-", true), Some(vec![0x1f])); // Ctrl+_
        let space = Key::Named(Named::Space);
        let ctrl_space = encode(
            &space,
            Location::Standard,
            Modifiers::CTRL,
            Some(" "),
            false,
            NORMAL,
        );
        assert_eq!(ctrl_space, Some(vec![0x00]));
        // No control code: whatever macOS typed.
        assert_eq!(ctrl("1", false), None);
    }

    #[test]
    fn option_as_meta_sends_esc_and_the_base_key() {
        let alt = Modifiers::ALT;
        let alt_shift = Modifiers::ALT | Modifiers::SHIFT;
        assert_eq!(chr("b", alt, Some("∫"), true), Some(b"\x1bb".to_vec()));
        assert_eq!(
            chr("b", alt_shift, Some("ı"), true),
            Some(b"\x1bB".to_vec())
        );
        assert_eq!(
            chr(".", alt_shift, Some("˘"), true),
            Some(b"\x1b>".to_vec())
        );
        // Option+e is a dead key on macOS: no text, but Meta still has the base key.
        assert_eq!(chr("e", alt, None, true), Some(b"\x1be".to_vec()));
        let ctrl_alt = Modifiers::CTRL | Modifiers::ALT;
        assert_eq!(chr("a", ctrl_alt, None, true), Some(b"\x1b\x01".to_vec()));
        // Not Meta: the character macOS composed.
        assert_eq!(chr("b", alt, Some("∫"), false), Some("∫".into()));

        let meta = |n: Named, text| {
            encode(&Key::Named(n), Location::Standard, alt, text, true, NORMAL).unwrap()
        };
        assert_eq!(meta(Named::Backspace, Some("\x7f")), b"\x1b\x7f");
        assert_eq!(meta(Named::Enter, Some("\r")), b"\x1b\r");
        assert_eq!(meta(Named::Space, Some("\u{a0}")), b"\x1b ");
        // Keys that don't type take Alt as a modifier parameter, Meta or not.
        assert_eq!(meta(Named::ArrowLeft, None), b"\x1b[1;3D");
        assert_eq!(named(Named::ArrowLeft, alt, NORMAL), b"\x1b[1;3D");
    }

    #[test]
    fn cmd_shortcuts_send_nothing() {
        assert_eq!(chr("q", Modifiers::LOGO, Some("q"), false), None);
        assert_eq!(
            chr("q", Modifiers::LOGO | Modifiers::ALT, Some("q"), true),
            None
        );
        let up = Key::Named(Named::ArrowUp);
        let cmd_up = encode(
            &up,
            Location::Standard,
            Modifiers::LOGO,
            None,
            false,
            NORMAL,
        );
        assert_eq!(cmd_up, None);
    }

    #[test]
    fn alternate_scroll_sends_arrows_on_the_alternate_screen() {
        let alt = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        assert_eq!(
            alternate_scroll(3, alt),
            Some(b"\x1b[A\x1b[A\x1b[A".to_vec())
        );
        assert_eq!(
            alternate_scroll(-2, alt | TermMode::APP_CURSOR),
            Some(b"\x1bOB\x1bOB".to_vec())
        );
        assert_eq!(alternate_scroll(3, TermMode::ALTERNATE_SCROLL), None);
        assert_eq!(alternate_scroll(3, TermMode::ALT_SCREEN), None);
    }
}
