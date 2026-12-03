//! Parsers for OSC 9 (iTerm2/ConEmu), OSC 99 (kitty), and OSC 777 `notify`
//! (rxvt-unicode / VTE). Input: the OSC body, without `ESC ]` or
//! terminator (see [`crate::scan`]). Tolerant: an invalid payload
//! returns `None`, never panics.
//!
//! OSC 99 `p=?` queries (terminal capabilities) produce no event: [`osc99_query_reply`]
//! builds the reply the caller writes to the pty.

/// If `body` is an OSC 99 `p=?` query (kitty), the reply to write to the pty:
/// `OSC 99 ; i=ID:p=? ; o=always:p=title,body ST`. This terminal implements neither click actions, nor close events, nor urgency, nor
/// sound, nor expiry: those keys are therefore absent (the protocol requires it); `o=always` is the value specified when no occasion is handled.
pub fn osc99_query_reply(body: &[u8]) -> Option<String> {
    let body = std::str::from_utf8(body).ok()?;
    let rest = body.strip_prefix("99;")?;
    let (meta, _payload) = rest.split_once(';')?;
    let mut id = None;
    let mut query = false;
    for kv in meta.split(':') {
        match kv.split_once('=') {
            Some(("p", "?")) => query = true,
            Some(("i", v)) => id = Some(v),
            _ => {}
        }
    }
    if !query {
        return None;
    }
    // The identifier is returned as-is when it is "safe" (specification: letters, digits, `-_/+.`), otherwise omitted.
    let id = id.filter(|v| !v.is_empty() && v.len() <= 256 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_/+.".contains(&b)));
    let i = id.map(|v| format!("i={v}:")).unwrap_or_default();
    Some(format!("\x1b]99;{i}p=?;o=always:p=title,body\x1b\\"))
}

use crate::state::AgentState;
use crate::text::{strip_controls, truncate_chars};
use std::collections::HashMap;

const MAX_BODY: usize = 1024;
const MAX_TITLE: usize = 256;
const MAX_PENDING: usize = 16;
const MAX_ACCUM: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Osc9,
    Osc99,
    Osc777,
    /// `termira msg notice` command.
    Msg,
}

/// When to display (kitty `o=` key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occasion {
    Always,
    Unfocused,
    Invisible,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawNotice {
    pub protocol: Protocol,
    pub title: Option<String>,
    pub body: String,
    pub urgency: Option<u8>,
    pub id: Option<String>,
    pub occasion: Occasion,
    /// Explicitly announced state (`msg notice --state` command).
    pub hint: Option<AgentState>,
}

impl RawNotice {
    pub fn simple(protocol: Protocol, body: &str) -> Self {
        RawNotice {
            protocol,
            title: None,
            body: body.to_string(),
            urgency: None,
            id: None,
            occasion: Occasion::Always,
            hint: None,
        }
    }

    /// Main text: body, or the title if the body is empty.
    pub fn text(&self) -> &str {
        if self.body.is_empty() {
            self.title.as_deref().unwrap_or("")
        } else {
            &self.body
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OscEvent {
    Notify(RawNotice),
    /// OSC 9;4 (ConEmu/Windows Terminal progress).
    Progress { state: u8, percent: Option<u8> },
    /// OSC 99 `p=close`.
    Close(String),
}

#[derive(Default)]
struct Pending {
    title: String,
    body: String,
    urgency: Option<u8>,
    occasion: Option<Occasion>,
}

/// Stateful parser (OSC 99 may arrive in several chunks).
#[derive(Default)]
pub struct OscParser {
    pending: HashMap<String, Pending>,
}

impl OscParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn parse(&mut self, body: &[u8]) -> Option<OscEvent> {
        let s = String::from_utf8_lossy(body);
        let (code, rest) = s.split_once(';')?;
        match code {
            "9" => parse_osc9(rest),
            "777" => parse_osc777(rest),
            "99" => self.parse_osc99(rest),
            _ => None,
        }
    }

    fn parse_osc99(&mut self, rest: &str) -> Option<OscEvent> {
        let (meta, payload) = rest.split_once(';')?;
        let mut id = String::new();
        let mut done = true;
        let mut ptype = "title";
        let mut b64 = false;
        let mut urgency = None;
        let mut occasion = None;
        for kv in meta.split(':').filter(|k| !k.is_empty()) {
            let Some((k, v)) = kv.split_once('=') else { continue };
            match k {
                "i" => id = v.chars().filter(|c| c.is_ascii_graphic()).take(64).collect(),
                "d" => done = v != "0",
                "p" => ptype = v,
                "e" => b64 = v == "1",
                "u" => urgency = v.parse::<u8>().ok().filter(|u| *u <= 2),
                "o" => {
                    occasion = match v {
                        "always" => Some(Occasion::Always),
                        "unfocused" => Some(Occasion::Unfocused),
                        "invisible" => Some(Occasion::Invisible),
                        _ => None,
                    }
                }
                _ => {}
            }
        }
        if ptype == "close" {
            self.pending.remove(&id);
            return Some(OscEvent::Close(id));
        }
        if !matches!(ptype, "title" | "body") {
            return None;
        }
        let text = if b64 {
            match base64_decode(payload) {
                Some(b) => String::from_utf8_lossy(&b).into_owned(),
                None => {
                    self.pending.remove(&id);
                    return None;
                }
            }
        } else {
            payload.to_string()
        };
        if self.pending.len() >= MAX_PENDING && !self.pending.contains_key(&id) {
            self.pending.clear();
        }
        let p = self.pending.entry(id.clone()).or_default();
        let target = if ptype == "title" { &mut p.title } else { &mut p.body };
        if target.len() + text.len() > MAX_ACCUM {
            self.pending.remove(&id);
            return None;
        }
        target.push_str(&text);
        if urgency.is_some() {
            p.urgency = urgency;
        }
        if occasion.is_some() {
            p.occasion = occasion;
        }
        if !done {
            return None;
        }
        let p = self.pending.remove(&id)?;
        let title = clean(&p.title, MAX_TITLE);
        let body = clean(&p.body, MAX_BODY);
        if title.is_empty() && body.is_empty() {
            return None;
        }
        Some(OscEvent::Notify(RawNotice {
            protocol: Protocol::Osc99,
            title: (!title.is_empty()).then_some(title),
            body,
            urgency: p.urgency,
            id: (!id.is_empty()).then_some(id),
            occasion: p.occasion.unwrap_or(Occasion::Always),
            hint: None,
        }))
    }
}

fn clean(s: &str, max: usize) -> String {
    truncate_chars(strip_controls(s).trim(), max)
}

fn parse_osc9(rest: &str) -> Option<OscEvent> {
    // OSC 9;4;st;pr: ConEmu progress.
    if let Some(p) = rest.strip_prefix("4;") {
        let mut it = p.split(';');
        let state = it.next()?.parse::<u8>().ok().filter(|s| *s <= 4)?;
        let percent = it.next().and_then(|v| v.parse::<u8>().ok()).map(|v| v.min(100));
        return Some(OscEvent::Progress { state, percent });
    }
    // Other numeric ConEmu subcommands (1..=12): not notifications.
    if let Some((n, _)) = rest.split_once(';') {
        if n.parse::<u8>().map(|v| (1..=12).contains(&v)).unwrap_or(false) {
            return None;
        }
    }
    let body = clean(rest, MAX_BODY);
    if body.is_empty() {
        return None;
    }
    Some(OscEvent::Notify(RawNotice::simple(Protocol::Osc9, &body)))
}

fn parse_osc777(rest: &str) -> Option<OscEvent> {
    let mut it = rest.splitn(3, ';');
    if it.next()? != "notify" {
        return None;
    }
    let title = clean(it.next()?, MAX_TITLE);
    let body = clean(it.next().unwrap_or(""), MAX_BODY);
    if title.is_empty() && body.is_empty() {
        return None;
    }
    Some(OscEvent::Notify(RawNotice {
        protocol: Protocol::Osc777,
        title: (!title.is_empty()).then_some(title),
        body,
        urgency: None,
        id: None,
        occasion: Occasion::Always,
        hint: None,
    }))
}

/// Standard Base64, padding optional; `None` if invalid.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if s.len() % 4 == 1 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(ev: Option<OscEvent>) -> RawNotice {
        match ev {
            Some(OscEvent::Notify(n)) => n,
            other => panic!("not a notification: {other:?}"),
        }
    }

    #[test]
    fn osc9_simple() {
        let n = notice(OscParser::new().parse(b"9;Build finished"));
        assert_eq!(n.protocol, Protocol::Osc9);
        assert_eq!(n.text(), "Build finished");
    }

    #[test]
    fn osc9_strips_escapes() {
        let n = notice(OscParser::new().parse(b"9;a\x1b[31mb\x1b[0m"));
        assert_eq!(n.body, "ab");
    }

    #[test]
    fn osc9_empty_and_conemu() {
        let mut p = OscParser::new();
        assert!(p.parse(b"9;").is_none());
        assert!(p.parse(b"9;1;500").is_none());
        assert!(p.parse(b"9;9;C:\\dir").is_none());
        assert_eq!(p.parse(b"9;4;1;42"), Some(OscEvent::Progress { state: 1, percent: Some(42) }));
        assert_eq!(p.parse(b"9;4;0"), Some(OscEvent::Progress { state: 0, percent: None }));
        assert!(p.parse(b"9;4;9;1").is_none());
    }

    #[test]
    fn osc9_text_with_semicolons() {
        let n = notice(OscParser::new().parse(b"9;done; 3 tasks left"));
        assert_eq!(n.body, "done; 3 tasks left");
    }

    #[test]
    fn osc777_notify() {
        let n = notice(OscParser::new().parse(b"777;notify;Claude Code;Need your approval; quickly"));
        assert_eq!(n.title.as_deref(), Some("Claude Code"));
        assert_eq!(n.body, "Need your approval; quickly");
        assert_eq!(n.protocol, Protocol::Osc777);
    }

    #[test]
    fn osc777_other_commands_ignored() {
        let mut p = OscParser::new();
        assert!(p.parse(b"777;precmd").is_none());
        assert!(p.parse(b"777;notify").is_none());
        assert!(p.parse(b"777;notify;;").is_none());
    }

    #[test]
    fn osc99_title_only() {
        let n = notice(OscParser::new().parse(b"99;;Hello world"));
        assert_eq!(n.title.as_deref(), Some("Hello world"));
        assert_eq!(n.text(), "Hello world");
    }

    #[test]
    fn osc99_chunked_title_and_body() {
        let mut p = OscParser::new();
        assert!(p.parse(b"99;i=1:d=0;Title").is_none());
        let n = notice(p.parse(b"99;i=1:p=body;The body"));
        assert_eq!(n.title.as_deref(), Some("Title"));
        assert_eq!(n.body, "The body");
        assert_eq!(n.id.as_deref(), Some("1"));
    }

    #[test]
    fn osc99_base64_and_urgency() {
        let n = notice(OscParser::new().parse(b"99;i=a:e=1:u=2:o=unfocused;SGVsbG8="));
        assert_eq!(n.title.as_deref(), Some("Hello"));
        assert_eq!(n.urgency, Some(2));
        assert_eq!(n.occasion, Occasion::Unfocused);
    }

    #[test]
    fn osc99_bad_base64_dropped() {
        let mut p = OscParser::new();
        assert!(p.parse(b"99;e=1;@@@@").is_none());
        assert!(p.pending.is_empty());
    }

    #[test]
    fn osc99_close_and_unknown_types() {
        let mut p = OscParser::new();
        assert!(p.parse(b"99;i=7:d=0;abc").is_none());
        assert_eq!(p.parse(b"99;i=7:p=close;"), Some(OscEvent::Close("7".into())));
        assert!(p.pending.is_empty());
        assert!(p.parse(b"99;p=?;").is_none());
        assert!(p.parse(b"99;p=icon;xx").is_none());
    }

    #[test]
    fn osc99_query_is_answered_with_capabilities() {
        assert_eq!(osc99_query_reply(b"99;i=abc:p=?;").as_deref(), Some("\x1b]99;i=abc:p=?;o=always:p=title,body\x1b\\"));
        // Key order does not matter; without an identifier, the `i` key is omitted.
        assert_eq!(osc99_query_reply(b"99;p=?:i=7;").as_deref(), Some("\x1b]99;i=7:p=?;o=always:p=title,body\x1b\\"));
        assert_eq!(osc99_query_reply(b"99;p=?;").as_deref(), Some("\x1b]99;p=?;o=always:p=title,body\x1b\\"));
        // Dubious identifier: never copied into the reply.
        let r = osc99_query_reply(b"99;i=a\x1b]:p=?;").unwrap();
        assert!(!r.contains("i=") && r.matches('\x1b').count() == 2, "{r:?}");
        // Not a query: nothing.
        assert_eq!(osc99_query_reply(b"99;i=1;hello"), None);
        assert_eq!(osc99_query_reply(b"99;p=body;hello"), None);
        assert_eq!(osc99_query_reply(b"9;1;hello"), None);
        assert_eq!(osc99_query_reply(b"99"), None);
        // The query text still produces no notification event.
        assert!(OscParser::new().parse(b"99;i=abc:p=?;").is_none());
    }

    #[test]
    fn osc99_malformed_is_none() {
        let mut p = OscParser::new();
        assert!(p.parse(b"99").is_none());
        assert!(p.parse(b"99;no-semicolon").is_none());
        assert!(p.parse(b"99;u=9;").is_none());
        assert!(p.parse(b"\xff\xfe").is_none());
    }

    #[test]
    fn osc99_pending_is_bounded() {
        let mut p = OscParser::new();
        for i in 0..100 {
            let m = format!("99;i={i}:d=0;x");
            p.parse(m.as_bytes());
        }
        assert!(p.pending.len() <= MAX_PENDING);
    }

    #[test]
    fn osc99_oversize_dropped() {
        let mut p = OscParser::new();
        let big = "x".repeat(3000);
        assert!(p.parse(format!("99;i=z:d=0;{big}").as_bytes()).is_none());
        assert!(p.parse(format!("99;i=z:d=0;{big}").as_bytes()).is_none());
        assert!(!p.pending.contains_key("z"));
    }

    #[test]
    fn long_body_truncated() {
        let b = format!("9;{}", "a".repeat(5000));
        let n = notice(OscParser::new().parse(b.as_bytes()));
        assert_eq!(n.body.chars().count(), MAX_BODY);
    }

    #[test]
    fn base64_cases() {
        assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(base64_decode("SGVsbG8").unwrap(), b"Hello");
        assert_eq!(base64_decode("").unwrap(), b"");
        assert!(base64_decode("A").is_none());
        assert!(base64_decode("ab!d").is_none());
    }
}
