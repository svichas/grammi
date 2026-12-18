//! Paste bytes for the PTY: bracketed when the program asked, otherwise newlines
//! are returns so the shell sees a line break.

/// Whether pasting `text` should wait for a confirmation. `text` uses `\n`.
pub fn confirm(text: &str, enabled: bool) -> bool {
    enabled && text.contains('\n')
}

/// The bytes to write. `\r\n` and `\r` become `\n` first.
pub fn encode(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = if bracketed {
        text
    } else {
        text.replace('\n', "\r")
    };
    if !bracketed {
        return text.into_bytes();
    }
    let mut out = b"\x1b[200~".to_vec();
    out.extend(text.into_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newline_asks_when_confirmation_is_on() {
        assert!(confirm("a\nb", true));
        assert!(confirm("a\n", true));
        assert!(!confirm("a\nb", false));
        assert!(!confirm("hello", true));
    }

    #[test]
    fn bracketed_paste_keeps_newlines_and_wraps_them() {
        assert_eq!(encode("a\r\nb", false), b"a\rb");
        assert_eq!(encode("a\nb", true), b"\x1b[200~a\nb\x1b[201~");
    }
}
