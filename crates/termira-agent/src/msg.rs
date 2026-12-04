//! Parses the arguments of `termira msg notice`: lets an agent
//! (or a hook script) declare its state without going through an OSC.
//!
//! ```text
//! termira msg notice [--pane N] [--state running|blocked|idle|done|error]
//!                          [--title TITLE] [--agent claude|codex|gemini|opencode|aider|generic]
//!                          [--] TEXT...
//! ```
//! The transport to the terminal (IPC socket) is not here.

use crate::osc::{Occasion, Protocol, RawNotice};
use crate::state::{AgentKind, AgentState};
use crate::text::{strip_controls, truncate_chars};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeCmd {
    pub pane: Option<u64>,
    pub agent: Option<AgentKind>,
    pub notice: RawNotice,
}

pub fn parse_notice_args(args: &[String]) -> Result<NoticeCmd, String> {
    let (mut pane, mut agent, mut state, mut title) = (None, None, None, None);
    let mut text: Vec<&str> = Vec::new();
    let mut i = 0;
    let mut only_text = false;
    while i < args.len() {
        let a = args[i].as_str();
        if only_text || !a.starts_with("--") {
            text.push(a);
            i += 1;
            continue;
        }
        if a == "--" {
            only_text = true;
            i += 1;
            continue;
        }
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (a, None),
        };
        let val = match inline {
            Some(v) => v,
            None => {
                i += 1;
                args.get(i).cloned().ok_or_else(|| format!("{name} expects a value"))?
            }
        };
        match name {
            "--pane" => pane = Some(val.parse::<u64>().map_err(|_| format!("invalid pane: {val}"))?),
            "--state" => state = Some(AgentState::from_id(&val).ok_or_else(|| format!("unknown state: {val}"))?),
            "--agent" => agent = Some(AgentKind::from_id(&val).ok_or_else(|| format!("unknown agent: {val}"))?),
            "--title" => title = Some(truncate_chars(strip_controls(&val).trim(), 256)),
            _ => return Err(format!("unknown option: {name}")),
        }
        i += 1;
    }
    let body = truncate_chars(strip_controls(&text.join(" ")).trim(), 1024);
    if body.is_empty() && title.is_none() && state.is_none() {
        return Err("text, title, or --state required".into());
    }
    Ok(NoticeCmd {
        pane,
        agent,
        notice: RawNotice {
            protocol: Protocol::Msg,
            title: title.filter(|t| !t.is_empty()),
            body,
            urgency: None,
            id: None,
            occasion: Occasion::Always,
            hint: state,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn full_command() {
        let c = parse_notice_args(&a(&["--pane", "4", "--state=blocked", "--title", "Codex", "need", "an", "OK"])).unwrap();
        assert_eq!(c.pane, Some(4));
        assert_eq!(c.notice.hint, Some(AgentState::Blocked));
        assert_eq!(c.notice.title.as_deref(), Some("Codex"));
        assert_eq!(c.notice.body, "need an OK");
        assert_eq!(c.notice.protocol, Protocol::Msg);
    }

    #[test]
    fn double_dash_stops_options() {
        let c = parse_notice_args(&a(&["--", "--state", "x"])).unwrap();
        assert_eq!(c.notice.body, "--state x");
        assert_eq!(c.notice.hint, None);
    }

    #[test]
    fn agent_option() {
        let c = parse_notice_args(&a(&["--agent", "gemini", "done"])).unwrap();
        assert_eq!(c.agent, Some(AgentKind::Gemini));
    }

    #[test]
    fn state_only_is_valid() {
        assert!(parse_notice_args(&a(&["--state", "done"])).is_ok());
    }

    #[test]
    fn errors() {
        assert!(parse_notice_args(&a(&[])).is_err());
        assert!(parse_notice_args(&a(&["--pane", "x", "t"])).is_err());
        assert!(parse_notice_args(&a(&["--state", "zzz", "t"])).is_err());
        assert!(parse_notice_args(&a(&["--bogus", "1", "t"])).is_err());
        assert!(parse_notice_args(&a(&["t", "--pane"])).is_err());
    }

    #[test]
    fn text_is_sanitized() {
        let c = parse_notice_args(&a(&["a\x1b[31mb\x07"])).unwrap();
        assert_eq!(c.notice.body, "ab");
    }
}
