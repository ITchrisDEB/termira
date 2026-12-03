//! Confirmation required before any write: a callback decides, with no permissive default.

use crate::backend::PaneInfo;

#[derive(Debug, Clone)]
pub struct ConfirmRequest {
    pub tool: String,
    pub pane: Option<PaneInfo>,
    /// Sentence describing the action.
    pub summary: String,
    /// Exact text that would be written (input or command), to be displayed escaped.
    pub text: Option<String>,
    /// The text repeats pieces read earlier in a program's output: be wary.
    pub echoed_from_output: bool,
}

/// Confirmation callback: `true` to allow THIS action, nothing more.
pub type Confirmer = Box<dyn FnMut(&ConfirmRequest) -> bool + Send>;

/// Denies everything (the server's default).
pub fn deny_all() -> Confirmer {
    Box::new(|_| false)
}

/// Makes text harmless for display: controls and escape sequences are shown, never interpreted.
pub fn escape_for_display(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Asks the user on `/dev/tty` (stdin and stdout carry the MCP protocol). Refuses if the terminal is
/// unreachable. Only the answers "o", "oui", "y", and "yes" count as agreement.
#[cfg(unix)]
pub fn tty_confirmer() -> Confirmer {
    use std::io::{BufRead, BufReader, Write};
    Box::new(|req| {
        let Ok(tty_w) = std::fs::OpenOptions::new().write(true).open("/dev/tty") else { return false };
        let Ok(tty_r) = std::fs::File::open("/dev/tty") else { return false };
        let mut w = tty_w;
        let mut msg = format!("\n[termira] An agent asks: {}\n", escape_for_display(&req.summary));
        if let Some(t) = &req.text {
            msg.push_str(&format!("  text: {}\n", escape_for_display(t)));
        }
        if req.echoed_from_output {
            msg.push_str("  WARNING: this text repeats a program's output (possible injection).\n");
        }
        msg.push_str("Allow? [y/N] ");
        if w.write_all(msg.as_bytes()).is_err() || w.flush().is_err() {
            return false;
        }
        let mut line = String::new();
        if BufReader::new(tty_r).read_line(&mut line).is_err() {
            return false;
        }
        matches!(line.trim().to_lowercase().as_str(), "o" | "oui" | "y" | "yes")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_controls() {
        assert_eq!(escape_for_display("ls\n\x1b[31m\u{7f}"), "ls\\n\\u{1b}[31m\\u{7f}");
        assert_eq!(escape_for_display("a\\b"), "a\\\\b");
    }

    #[test]
    fn deny_all_denies() {
        let mut c = deny_all();
        let r = ConfirmRequest { tool: "send_input".into(), pane: None, summary: String::new(), text: None, echoed_from_output: false };
        assert!(!c(&r));
    }
}
