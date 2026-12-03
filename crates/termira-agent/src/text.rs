//! Sanitization of untrusted text (agent output, OSC payloads).
//!
//! Any text coming from an agent may contain escape sequences:
//! they are removed before display or logging (anti-injection).

/// Removes CSI/OSC/other ESC sequences and control characters.
/// A tab becomes a space; the newline is dropped.
pub fn strip_controls(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.next() {
                Some('[') => {
                    for n in it.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(n) = it.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            it.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Truncates to `max` characters (appends `…` if cut).
pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

const BOX_CHARS: &[char] = &[
    '│', '─', '╭', '╮', '╰', '╯', '┌', '┐', '└', '┘', '├', '┤', '┬', '┴', '┼', '║', '═', '|',
];

/// Removes spaces and frame characters from the edges of a line.
pub fn trim_frame(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || BOX_CHARS.contains(&c))
}

/// Agent interface chrome lines, with no useful information.
const CHROME: &[&str] = &[
    "? for shortcuts",
    "esc to interrupt",
    "shift+tab to cycle",
    "ctrl+c to exit",
    "auto-compact",
    "bypass permissions",
    "press ctrl-c again",
    "context left",
];

/// True if the line is decorative (frame, lone spinner, bottom-of-screen help).
pub fn is_decorative(line: &str) -> bool {
    let t = trim_frame(line);
    if !t.chars().any(|c| c.is_alphanumeric()) {
        return true;
    }
    let low = t.to_lowercase();
    CHROME.iter().any(|c| low.contains(c))
}

/// Last useful line of a screen: non-empty, not decorative, sanitized.
pub fn last_useful_line(lines: &[String]) -> Option<String> {
    lines.iter().rev().find_map(|l| {
        let clean = strip_controls(l);
        let t = trim_frame(&clean);
        if is_decorative(t) {
            None
        } else {
            Some(truncate_chars(t, 200))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_csi_and_osc() {
        assert_eq!(strip_controls("\x1b[31mred\x1b[0m"), "red");
        assert_eq!(strip_controls("a\x1b]0;title\x07b"), "ab");
        assert_eq!(strip_controls("a\x1b]8;;http://x\x1b\\link"), "alink");
    }

    #[test]
    fn strip_misc_controls() {
        assert_eq!(strip_controls("a\tb\r\n\x07c"), "a bc");
    }

    #[test]
    fn truncate() {
        assert_eq!(truncate_chars("abcdef", 4), "abc…");
        assert_eq!(truncate_chars("abc", 4), "abc");
        assert_eq!(truncate_chars("éééé", 4), "éééé");
    }

    #[test]
    fn decorative_lines() {
        assert!(is_decorative("╭────────╮"));
        assert!(is_decorative("  ? for shortcuts"));
        assert!(is_decorative("✻"));
        assert!(!is_decorative("│ Edit file src/main.rs │"));
    }

    #[test]
    fn useful_line_skips_chrome() {
        let l = vec![
            "Wrote 3 files".to_string(),
            "╭──────╮".to_string(),
            "│ >    │".to_string(),
            "  ? for shortcuts".to_string(),
        ];
        assert_eq!(last_useful_line(&l).as_deref(), Some("Wrote 3 files"));
    }

    #[test]
    fn useful_line_none() {
        assert_eq!(last_useful_line(&["".into(), "───".into()]), None);
    }
}
