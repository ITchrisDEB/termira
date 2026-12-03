//! Secure paste, with or without bracketed paste.
//!
//! Pasted text is sanitized: ESC and ETX (0x03) are always removed (a pasted ESC could
//! close the bracketed paste and cause commands to run; ETX interrupts the
//! program), as are the other C0 control characters (except tab, line
//! feed, and carriage return), DEL, and the C1 controls (U+0080 through U+009F, including 8-bit CSI).
//! Line endings become CR, as when typing. A warning the
//! UI can use describes what was neutralized or what remains risky.

use crate::term::TermMode;

/// What the UI can report before (or after) a paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PasteWarning {
    /// Number of control characters removed (ESC, ETX, and other C0/C1, DEL).
    pub removed_controls: usize,
    /// Among them, the number of ESC.
    pub removed_escapes: usize,
    /// The text contained the paste-end sequence `ESC [ 201 ~` (an escape attempt).
    pub had_paste_end_marker: bool,
    /// The text contains several lines: without bracketed mode, each line runs immediately.
    pub multiline_unbracketed: bool,
}

impl PasteWarning {
    /// True when there is something to show the user.
    pub fn is_suspicious(&self) -> bool {
        self.removed_controls > 0 || self.had_paste_end_marker || self.multiline_unbracketed
    }
}

/// Result of [`sanitize_paste`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedPaste {
    /// Bytes to write to the PTY (with the 200~/201~ markers when bracketed mode is active).
    pub bytes: Vec<u8>,
    pub warning: PasteWarning,
}

fn is_removed(c: char) -> bool {
    let v = c as u32;
    match v {
        0x09 | 0x0a | 0x0d => false,
        0..=0x1f | 0x7f | 0x80..=0x9f => true,
        _ => false,
    }
}

/// Sanitizes `text` for the current mode and returns the bytes with the warning.
pub fn sanitize_paste(text: &str, mode: TermMode) -> SanitizedPaste {
    let bracketed = mode.contains(TermMode::BRACKETED_PASTE);
    let mut warning = PasteWarning {
        had_paste_end_marker: text.contains("\x1b[201~"),
        ..Default::default()
    };
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut lines = 1usize;
    while let Some(c) = chars.next() {
        if is_removed(c) {
            warning.removed_controls += 1;
            if c == '\u{1b}' {
                warning.removed_escapes += 1;
            }
            continue;
        }
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                clean.push('\r');
                lines += 1;
            }
            '\n' => {
                clean.push('\r');
                lines += 1;
            }
            _ => clean.push(c),
        }
    }
    // A single trailing return (a complete line) does not count as multiline.
    let trailing = clean.ends_with('\r');
    warning.multiline_unbracketed = !bracketed && lines - usize::from(trailing) > 1;
    let bytes = if bracketed {
        let mut v = b"\x1b[200~".to_vec();
        v.extend_from_slice(clean.as_bytes());
        v.extend_from_slice(b"\x1b[201~");
        v
    } else {
        clean.into_bytes()
    };
    SanitizedPaste { bytes, warning }
}

/// Bytes to send for a paste (old API; the warning is ignored).
pub fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    sanitize_paste(text, mode).bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_passes_through() {
        assert_eq!(paste_bytes("héllo wörld 日本", TermMode::empty()), "héllo wörld 日本".as_bytes());
    }

    #[test]
    fn browser_crlf_and_nbsp_kept() {
        let s = sanitize_paste("a\r\nb\u{a0}c\n", TermMode::empty());
        assert_eq!(s.bytes, "a\rb\u{a0}c\r".as_bytes());
        assert!(s.warning.multiline_unbracketed);
    }

    #[test]
    fn bracketed_wraps_and_strips_escape() {
        let s = sanitize_paste("x\x1b[201~rm", TermMode::BRACKETED_PASTE);
        assert_eq!(s.bytes, b"\x1b[200~x[201~rm\x1b[201~");
        assert!(s.warning.had_paste_end_marker && s.warning.removed_escapes == 1);
    }

    #[test]
    fn controls_and_c1_removed() {
        let s = sanitize_paste("a\x03b\x7fc\u{9b}d\te", TermMode::empty());
        assert_eq!(s.bytes, b"abcd\te");
        assert_eq!(s.warning.removed_controls, 3);
    }

    #[test]
    fn multiline_flagged_only_without_bracketed() {
        assert!(sanitize_paste("a\nb", TermMode::empty()).warning.multiline_unbracketed);
        assert!(!sanitize_paste("a\nb", TermMode::BRACKETED_PASTE).warning.multiline_unbracketed);
    }
}
