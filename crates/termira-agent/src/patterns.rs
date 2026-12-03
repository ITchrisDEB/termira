//! Detection patterns on the visible output.
//!
//! Pattern syntax (no regex, case-insensitive): literal substring;
//! `*` = any sequence; `^` at the start anchors to the start of the
//! line; `$` at the end anchors to the end.

use crate::state::{AgentKind, AgentState};
use crate::text::{strip_controls, trim_frame};

pub const DEFAULT_WINDOW: usize = 14;

/// Whether a pattern matches a line.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pat = pattern.to_lowercase();
    let text = text.to_lowercase();
    let (p, start) = match pat.strip_prefix('^') {
        Some(r) => (r, true),
        None => (pat.as_str(), false),
    };
    let (p, end) = match p.strip_suffix('$') {
        Some(r) => (r, true),
        None => (p, false),
    };
    let segs: Vec<&str> = p.split('*').collect();
    let last = segs.len() - 1;
    if segs.len() == 1 {
        return match (start, end) {
            (true, true) => text == p,
            (true, false) => text.starts_with(p),
            (false, true) => text.ends_with(p),
            (false, false) => text.contains(p),
        };
    }
    let mut pos = 0usize;
    for (i, seg) in segs.iter().enumerate() {
        if seg.is_empty() {
            continue;
        }
        if i == 0 && start {
            if !text.starts_with(seg) {
                return false;
            }
            pos = seg.len();
        } else if i == last && end {
            return text.len() >= pos + seg.len() && text.ends_with(seg);
        } else {
            match text[pos..].find(seg) {
                Some(ix) => pos += ix + seg.len(),
                None => return false,
            }
        }
    }
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub state: AgentState,
    pub pattern: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub state: AgentState,
    pub pattern: String,
    pub line: String,
}

/// Priority among states detected at the same time (0 = highest).
pub fn priority(s: AgentState) -> u8 {
    match s {
        AgentState::Blocked => 0,
        AgentState::Error => 1,
        AgentState::Running => 2,
        AgentState::Done => 3,
        AgentState::Idle => 4,
    }
}

#[derive(Debug, Clone)]
pub struct RuleSet {
    pub kind: AgentKind,
    pub window: usize,
    pub rules: Vec<Rule>,
}

impl RuleSet {
    pub fn new(kind: AgentKind) -> Self {
        RuleSet { kind, window: DEFAULT_WINDOW, rules: Vec::new() }
    }

    /// Best detection in the last non-empty lines (`window`).
    pub fn detect(&self, lines: &[String]) -> Option<Detection> {
        let tail = tail_lines(lines, self.window);
        let mut best: Option<Detection> = None;
        for line in tail.iter().rev() {
            for r in &self.rules {
                if glob_match(&r.pattern, line)
                    && !best.as_ref().is_some_and(|b| priority(r.state) >= priority(b.state))
                {
                    best = Some(Detection {
                        state: r.state,
                        pattern: r.pattern.clone(),
                        line: line.clone(),
                    });
                }
            }
        }
        best
    }
}

/// Last `n` non-empty lines, sanitized and without a frame.
pub fn tail_lines(lines: &[String], n: usize) -> Vec<String> {
    let mut v: Vec<String> = lines
        .iter()
        .map(|l| trim_frame(&strip_controls(l)).to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let cut = v.len().saturating_sub(n);
    v.drain(..cut);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_basic() {
        assert!(glob_match("do you want", "Do you want to proceed?"));
        assert!(!glob_match("do you want", "nothing"));
        assert!(glob_match("^do you", "Do you want"));
        assert!(!glob_match("^you", "Do you want"));
        assert!(glob_match("want$", "Do you want"));
        assert!(!glob_match("you$", "Do you want"));
        assert!(glob_match("^abc$", "ABC"));
        assert!(!glob_match("^abc$", "abcd"));
    }

    #[test]
    fn glob_wildcards() {
        assert!(glob_match("working (*esc to interrupt", "Working (3s • esc to interrupt)"));
        assert!(glob_match("a*b*c", "xxaxxbxxcxx"));
        assert!(!glob_match("a*b*c", "xxcxxbxxaxx"));
        assert!(glob_match("^api error*", "API Error: 529 overloaded"));
        assert!(glob_match("*", "anything"));
        assert!(glob_match("^a*z$", "a---z"));
        assert!(!glob_match("^a*z$", "a---zy"));
        assert!(!glob_match("ab*b$", "ab"));
    }

    #[test]
    fn glob_unicode_safe() {
        assert!(glob_match("é*ï", "xéééïx"));
        assert!(!glob_match("^ß*ß$", "ß"));
    }

    fn set() -> RuleSet {
        let mut s = RuleSet::new(AgentKind::Generic);
        s.rules.push(Rule { state: AgentState::Running, pattern: "esc to interrupt".into() });
        s.rules.push(Rule { state: AgentState::Blocked, pattern: "[y/n]".into() });
        s
    }

    #[test]
    fn blocked_beats_running() {
        let lines = vec!["esc to interrupt".to_string(), "Continue? [y/n]".to_string()];
        assert_eq!(set().detect(&lines).unwrap().state, AgentState::Blocked);
    }

    #[test]
    fn window_limits_scope() {
        let mut s = set();
        s.window = 2;
        let lines: Vec<String> =
            vec!["Continue? [y/n]".into(), "a".into(), "b".into(), "".into(), "".into()];
        assert!(s.detect(&lines).is_none());
        s.window = 3;
        assert!(s.detect(&lines).is_some());
    }

    #[test]
    fn framed_lines_match() {
        let lines = vec!["│ Continue? [y/n] │".to_string()];
        let d = set().detect(&lines).unwrap();
        assert_eq!(d.line, "Continue? [y/n]");
    }

    #[test]
    fn escapes_do_not_hide_text() {
        let lines = vec!["\x1b[1mContinue?\x1b[0m [y/n]".to_string()];
        assert!(set().detect(&lines).is_some());
    }
}
