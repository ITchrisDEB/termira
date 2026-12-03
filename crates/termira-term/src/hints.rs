//! Detect things worth clicking on in the visible screen: URLs, e-mail addresses, file paths
//! (optionally with `:line:col`), git hashes, IPv4 addresses, OSC 8 hyperlinks and user rules.
//! Inspired by kitty's `hints` kitten (Terminator issue #669).

use std::path::Path;

use crate::grid::Dimensions;
use crate::index::{Column, Line, Point};
use crate::minire::Regex;
use crate::search::{Logical, logical_lines};
use crate::term::Term;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HintKind {
    Url,
    Email,
    Path,
    Hash,
    Ip,
    Hyperlink,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub kind: HintKind,
    /// The matched text (for hyperlinks, the target URI).
    pub text: String,
    pub start: Point,
    pub end: Point,
}

impl Hint {
    pub fn contains(&self, p: Point) -> bool {
        p >= self.start && p <= self.end
    }
}

pub struct Detector {
    url: Regex,
    email: Regex,
    path: Regex,
    hash: Regex,
    ip: Regex,
    custom: Vec<(String, Regex)>,
}

impl Default for Detector {
    fn default() -> Self {
        Detector::new(&[]).expect("built-in patterns are valid")
    }
}

impl Detector {
    pub fn new(custom: &[(String, String)]) -> Result<Detector, crate::minire::Error> {
        let mut c = Vec::new();
        for (name, pat) in custom {
            c.push((name.clone(), Regex::new(pat)?));
        }
        Ok(Detector {
            url: Regex::new(r#"(https?|ftp|file|ssh|git|sftp)://[^\s<>"'`|\\^{}]+"#)?,
            email: Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}")?,
            path: Regex::new(r"(~|\.{1,2})?/?[\w.+@\-]+(/[\w.+@\-]+)+(:\d+(:\d+)?)?|~?/[\w.+@\-]+(:\d+(:\d+)?)?")?,
            hash: Regex::new(r"\b[0-9a-f]{7,40}\b")?,
            ip: Regex::new(r"\b\d{1,3}(\.\d{1,3}){3}(:\d+)?\b")?,
            custom: c,
        })
    }

    /// Hints on the visible screen. `cwd` is used to check that relative paths exist.
    pub fn detect<T>(&self, term: &Term<T>, cwd: Option<&Path>) -> Vec<Hint> {
        let offset = term.grid().display_offset() as i32;
        let first = Line(-offset);
        let last = Line(-offset + term.screen_lines() as i32 - 1);
        let mut out: Vec<Hint> = Vec::new();
        out.extend(self.hyperlinks(term, first, last));
        for lg in logical_lines(term, first, last) {
            self.scan(&lg, cwd, &mut out);
        }
        // Earlier (more specific) hints win over overlapping later ones.
        let mut kept: Vec<Hint> = Vec::new();
        for h in out {
            if !kept.iter().any(|k| h.start <= k.end && k.start <= h.end) {
                kept.push(h);
            }
        }
        kept.sort_by_key(|h| (h.start.line, h.start.column));
        kept
    }

    fn hyperlinks<T>(&self, term: &Term<T>, first: Line, last: Line) -> Vec<Hint> {
        let mut out: Vec<Hint> = Vec::new();
        let cols = term.columns();
        for l in first.0..=last.0 {
            let row = &term.grid()[Line(l)];
            let mut c = 0;
            while c < cols {
                if let Some(h) = row[Column(c)].hyperlink() {
                    let uri = h.uri().to_string();
                    let start = c;
                    while c + 1 < cols && row[Column(c + 1)].hyperlink().is_some_and(|n| n.uri() == uri) {
                        c += 1;
                    }
                    out.push(Hint {
                        kind: HintKind::Hyperlink,
                        text: uri,
                        start: Point::new(Line(l), Column(start)),
                        end: Point::new(Line(l), Column(c)),
                    });
                }
                c += 1;
            }
        }
        out
    }

    fn scan(&self, lg: &Logical, cwd: Option<&Path>, out: &mut Vec<Hint>) {
        let push = |kind: HintKind, s: usize, e: usize, out: &mut Vec<Hint>| {
            if e > s {
                out.push(Hint { kind, text: lg.chars[s..e].iter().collect(), start: lg.points[s], end: lg.points[e - 1] });
            }
        };
        for (name, re) in &self.custom {
            for (s, e) in re.find_all(&lg.chars) {
                push(HintKind::Custom(name.clone()), s, e, out);
            }
        }
        for (s, e) in self.url.find_all(&lg.chars) {
            push(HintKind::Url, s, trim_url_end(&lg.chars, s, e), out);
        }
        for (s, e) in self.email.find_all(&lg.chars) {
            push(HintKind::Email, s, e, out);
        }
        for (s, e) in self.ip.find_all(&lg.chars) {
            let t: String = lg.chars[s..e].iter().collect();
            let host = t.split(':').next().unwrap_or("");
            if host.split('.').all(|p| p.parse::<u16>().is_ok_and(|n| n <= 255)) {
                push(HintKind::Ip, s, e, out);
            }
        }
        for (s, e) in self.path.find_all(&lg.chars) {
            let e = trim_trailing_punct(&lg.chars, s, e);
            let text: String = lg.chars[s..e].iter().collect();
            let file = strip_line_col(&text).0;
            if path_exists(file, cwd) {
                push(HintKind::Path, s, e, out);
            }
        }
        for (s, e) in self.hash.find_all(&lg.chars) {
            let t = &lg.chars[s..e];
            if t.iter().any(|c| c.is_ascii_digit()) && t.iter().any(|c| c.is_ascii_alphabetic()) {
                push(HintKind::Hash, s, e, out);
            }
        }
    }
}

fn trim_trailing_punct(c: &[char], s: usize, mut e: usize) -> usize {
    while e > s && matches!(c[e - 1], '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"') {
        e -= 1;
    }
    e
}

fn trim_url_end(c: &[char], s: usize, mut e: usize) -> usize {
    loop {
        e = trim_trailing_punct(c, s, e);
        if e > s && matches!(c[e - 1], ')' | ']' | '}' | '>') {
            let (open, close) = match c[e - 1] {
                ')' => ('(', ')'),
                ']' => ('[', ']'),
                '}' => ('{', '}'),
                _ => ('<', '>'),
            };
            let opens = c[s..e].iter().filter(|x| **x == open).count();
            let closes = c[s..e].iter().filter(|x| **x == close).count();
            if closes > opens {
                e -= 1;
                continue;
            }
        }
        return e;
    }
}

/// Split `path:line:col` into its parts.
pub fn strip_line_col(s: &str) -> (&str, Option<u32>, Option<u32>) {
    let mut parts = s.rsplitn(3, ':');
    let last = parts.next().unwrap_or("");
    let mid = parts.next();
    let first = parts.next();
    match (first, mid, last.parse::<u32>()) {
        (Some(f), Some(m), Ok(c)) if m.parse::<u32>().is_ok() => (f, m.parse().ok(), Some(c)),
        (None, Some(m), Ok(l)) => (m, Some(l), None),
        _ => (s, None, None),
    }
}

fn path_exists(p: &str, cwd: Option<&Path>) -> bool {
    if p.len() < 2 {
        return false;
    }
    let path = if let Some(rest) = p.strip_prefix("~/") {
        match std::env::var_os("HOME") {
            Some(h) => Path::new(&h).join(rest),
            None => return false,
        }
    } else if p.starts_with('/') {
        Path::new(p).to_path_buf()
    } else {
        match cwd {
            Some(c) => c.join(p),
            None => return false,
        }
    };
    path.exists()
}

/// Schemes a link may open with the opener program (`xdg-open` by default).
pub const OPENABLE_SCHEMES: &[&str] = &["http", "https", "ftp", "ftps", "mailto", "file"];

/// May a link that came from a program's output (OSC 8 hyperlink, detected URL) be passed to the opener program?
/// `Err`: the reason, to show the user. Refused: empty text or more than 2048 bytes, control characters or spaces (which could
/// split the argument), a leading `-` (would be taken as an option of the opener), a missing scheme or one outside [`OPENABLE_SCHEMES`]
/// (`javascript:`, `vscode:`, `ssh:`, and other handlers that execute something).
pub fn check_openable(uri: &str) -> Result<(), String> {
    if uri.is_empty() || uri.len() > 2048 {
        return Err("link is empty or too long".into());
    }
    if uri.starts_with('-') {
        return Err("link starts with `-` (would be read as an option)".into());
    }
    if uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("link contains control characters or spaces".into());
    }
    let scheme = uri.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)));
    match scheme {
        Some(s) if OPENABLE_SCHEMES.contains(&s.as_str()) => Ok(()),
        Some(s) => Err(format!("refused to open a `{s}:` link (allowed: {})", OPENABLE_SCHEMES.join(", "))),
        None => Err("link has no scheme".into()),
    }
}

#[cfg(test)]
mod openable_tests {
    use super::check_openable;

    #[test]
    fn schemas_surs_acceptes() {
        for ok in ["https://example.com/a?b=1#c", "HTTP://EXAMPLE.COM", "mailto:me@example.org", "ftp://h/f", "file:///home/u/doc.txt"] {
            assert_eq!(check_openable(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn schemas_dangereux_et_pieges_refuses() {
        for bad in [
            "javascript:alert(1)",
            "vscode://file/etc/passwd",
            "ssh://host",
            "data:text/html;base64,AAAA",
            "--help",
            "-new-window",
            "https://a b",
            "https://a\nb",
            "https://a\x1b[31m",
            "example.com",
            "",
            "://x",
            "1http://x",
        ] {
            assert!(check_openable(bad).is_err(), "{bad:?} should be refused");
        }
        assert!(check_openable(&format!("https://x/{}", "a".repeat(3000))).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::VoidListener;
    use crate::term::Config;
    use crate::vte::ansi::{Processor, StdSyncHandler};

    struct Sz(usize, usize);
    impl Dimensions for Sz {
        fn total_lines(&self) -> usize {
            self.1
        }
        fn screen_lines(&self) -> usize {
            self.1
        }
        fn columns(&self) -> usize {
            self.0
        }
    }

    fn term_with(text: &str) -> Term<VoidListener> {
        let mut t = Term::new(Config::default(), &Sz(100, 6), VoidListener);
        let mut p: Processor<StdSyncHandler> = Processor::new();
        p.advance(&mut t, text.as_bytes());
        t
    }

    fn kinds(h: &[Hint]) -> Vec<(HintKind, String)> {
        h.iter().map(|h| (h.kind.clone(), h.text.clone())).collect()
    }

    #[test]
    fn urls_emails_hashes() {
        let t = term_with("see (https://example.com/a_b?x=1). mail me@ex.org commit 1a2b3c4d5e done\r\n");
        let h = Detector::default().detect(&t, None);
        let k = kinds(&h);
        assert!(k.contains(&(HintKind::Url, "https://example.com/a_b?x=1".into())), "{k:?}");
        assert!(k.contains(&(HintKind::Email, "me@ex.org".into())), "{k:?}");
        assert!(k.contains(&(HintKind::Hash, "1a2b3c4d5e".into())), "{k:?}");
    }

    #[test]
    fn existing_paths_with_line() {
        // /etc/hosts exists on Linux and macOS (/etc/hostname does not exist on macOS).
        let t = term_with("error at /etc/hosts:12:5 and /nonexistent/xyz:1\r\n");
        let h = Detector::default().detect(&t, None);
        let k = kinds(&h);
        assert!(k.iter().any(|(kind, t)| *kind == HintKind::Path && t == "/etc/hosts:12:5"), "{k:?}");
        assert!(!k.iter().any(|(_, t)| t.contains("nonexistent")), "{k:?}");
    }

    #[test]
    fn osc8_and_custom() {
        let t = term_with("\x1b]8;;https://rust-lang.org\x1b\\Rust\x1b]8;;\x1b\\ and JIRA-123\r\n");
        let d = Detector::new(&[("jira".into(), "[A-Z]{2,}-[0-9]+".into())]).unwrap();
        let k = kinds(&d.detect(&t, None));
        assert!(k.contains(&(HintKind::Hyperlink, "https://rust-lang.org".into())), "{k:?}");
        assert!(k.contains(&(HintKind::Custom("jira".into()), "JIRA-123".into())), "{k:?}");
    }

    #[test]
    fn ip_validation_and_line_col() {
        let t = term_with("host 192.0.2.10:3000 and 999.1.1.1\r\n");
        let k = kinds(&Detector::default().detect(&t, None));
        assert!(k.contains(&(HintKind::Ip, "192.0.2.10:3000".into())), "{k:?}");
        assert!(!k.iter().any(|(_, t)| t.starts_with("999")));
        assert_eq!(strip_line_col("a/b.rs:10:2"), ("a/b.rs", Some(10), Some(2)));
        assert_eq!(strip_line_col("a/b.rs:10"), ("a/b.rs", Some(10), None));
        assert_eq!(strip_line_col("a/b.rs"), ("a/b.rs", None, None));
    }
}
