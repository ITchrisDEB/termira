//! Pattern file in simplified TOML (data only).
//!
//! ```text
//! [claude]            # section = agent identifier (claude, codex, gemini, opencode, aider, generic)
//! window = 20         # number of visible lines examined
//! replace = true      # ignore this section's default patterns
//! blocked = "Do you want to proceed?"   # keys: running blocked idle done error
//! error = "^API Error*"                  # repeatable key
//! ```
//! Comments start with `#` outside quotes.

use crate::defaults::DEFAULT_PATTERNS;
use crate::patterns::{priority, Detection, Rule, RuleSet, DEFAULT_WINDOW};
use crate::state::{AgentKind, AgentState};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone)]
pub struct PatternConfig {
    pub sets: Vec<RuleSet>,
}

impl Default for PatternConfig {
    fn default() -> Self {
        let mut c = PatternConfig { sets: Vec::new() };
        c.apply(DEFAULT_PATTERNS).expect("default patterns are valid");
        c
    }
}

impl PatternConfig {
    /// Empty configuration (no default patterns).
    pub fn empty() -> Self {
        PatternConfig { sets: Vec::new() }
    }

    /// Defaults plus the user file.
    pub fn with_user(text: &str) -> Result<Self, ConfigError> {
        let mut c = Self::default();
        c.apply(text)?;
        Ok(c)
    }

    pub fn set(&self, kind: AgentKind) -> Option<&RuleSet> {
        self.sets.iter().find(|s| s.kind == kind)
    }

    fn set_mut(&mut self, kind: AgentKind) -> &mut RuleSet {
        if let Some(i) = self.sets.iter().position(|s| s.kind == kind) {
            return &mut self.sets[i];
        }
        self.sets.push(RuleSet::new(kind));
        self.sets.last_mut().expect("just added")
    }

    /// Detection for an agent: its patterns, then the generic patterns.
    pub fn detect(&self, kind: AgentKind, lines: &[String]) -> Option<Detection> {
        let specific = if kind == AgentKind::Generic {
            None
        } else {
            self.set(kind).and_then(|s| s.detect(lines))
        };
        let generic = self.set(AgentKind::Generic).and_then(|s| s.detect(lines));
        match (specific, generic) {
            (Some(a), Some(b)) => Some(if priority(b.state) < priority(a.state) { b } else { a }),
            (a, b) => a.or(b),
        }
    }

    /// Adds the contents of a pattern file.
    pub fn apply(&mut self, text: &str) -> Result<(), ConfigError> {
        let mut cur: Option<AgentKind> = None;
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let err = |m: String| ConfigError { line: n, message: m };
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                let k = AgentKind::from_id(name)
                    .ok_or_else(|| err(format!("unknown section [{}]", name.trim())))?;
                cur = Some(k);
                self.set_mut(k);
                continue;
            }
            let kind = cur.ok_or_else(|| err("key outside a section".into()))?;
            let (key, val) = line
                .split_once('=')
                .ok_or_else(|| err("expected \"key = value\"".into()))?;
            let (key, val) = (key.trim(), val.trim());
            match key {
                "window" => {
                    let w: usize = val.parse().map_err(|_| err("window: integer expected".into()))?;
                    if !(1..=200).contains(&w) {
                        return Err(err("window: between 1 and 200".into()));
                    }
                    self.set_mut(kind).window = w;
                }
                "replace" => match val {
                    "true" => self.set_mut(kind).rules.clear(),
                    "false" => {}
                    _ => return Err(err("replace: true or false".into())),
                },
                _ => {
                    let st = AgentState::from_id(key)
                        .ok_or_else(|| err(format!("unknown key \"{key}\"")))?;
                    let pat = parse_string(val).map_err(err)?;
                    if pat.is_empty() {
                        return Err(err("empty pattern".into()));
                    }
                    let set = self.set_mut(kind);
                    set.rules.push(Rule { state: st, pattern: pat });
                }
            }
        }
        // A section created without a window keeps the default value.
        for s in &mut self.sets {
            if s.window == 0 {
                s.window = DEFAULT_WINDOW;
            }
        }
        Ok(())
    }
}

/// Removes a `#` comment that sits outside quotes.
fn strip_comment(s: &str) -> &str {
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in s.char_indices() {
        if esc {
            esc = false;
            continue;
        }
        match c {
            '\\' if in_str => esc = true,
            '"' => in_str = !in_str,
            '#' if !in_str => return &s[..i],
            _ => {}
        }
    }
    s
}

/// Quoted string (escapes `\"` `\\` `\n` `\t`) or a bare word.
fn parse_string(v: &str) -> Result<String, String> {
    let Some(inner) = v.strip_prefix('"') else {
        if v.contains('"') {
            return Err("misplaced quotes".into());
        }
        return Ok(v.to_string());
    };
    let mut out = String::new();
    let mut it = inner.chars();
    loop {
        match it.next() {
            None => return Err("unterminated string".into()),
            Some('"') => {
                return if it.as_str().trim().is_empty() {
                    Ok(out)
                } else {
                    Err("text after the string".into())
                };
            }
            Some('\\') => match it.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                _ => return Err("unknown escape".into()),
            },
            Some(c) => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn defaults_parse() {
        let c = PatternConfig::default();
        for k in [AgentKind::ClaudeCode, AgentKind::Codex, AgentKind::Gemini, AgentKind::OpenCode, AgentKind::Aider, AgentKind::Generic] {
            assert!(!c.set(k).unwrap().rules.is_empty(), "{k:?}");
        }
    }

    #[test]
    fn parse_user_file() {
        let mut c = PatternConfig::empty();
        c.apply("[claude]\nwindow = 5 # note\nblocked = \"a # b\"\nerror = nu\n").unwrap();
        let s = c.set(AgentKind::ClaudeCode).unwrap();
        assert_eq!(s.window, 5);
        assert_eq!(s.rules[0].pattern, "a # b");
        assert_eq!(s.rules[1].pattern, "nu");
    }

    #[test]
    fn replace_drops_defaults() {
        let c = PatternConfig::with_user("[gemini]\nreplace = true\nblocked = \"zzz\"\n").unwrap();
        assert_eq!(c.set(AgentKind::Gemini).unwrap().rules.len(), 1);
        assert!(c.detect(AgentKind::Gemini, &l(&["Apply this change?"])).is_none());
        assert!(c.detect(AgentKind::Gemini, &l(&["zzz"])).is_some());
    }

    #[test]
    fn errors_have_line_numbers() {
        let mut c = PatternConfig::empty();
        assert_eq!(c.apply("[nope]").unwrap_err().line, 1);
        assert_eq!(c.apply("\n\nblocked = \"x\"").unwrap_err().line, 3);
        assert!(c.apply("[claude]\nblocked = \"x").is_err());
        assert!(c.apply("[claude]\nfoo = \"x\"").is_err());
        assert!(c.apply("[claude]\nwindow = 0").is_err());
        assert!(c.apply("[claude]\nwindow = abc").is_err());
        assert!(c.apply("[claude]\nblocked = \"\"").is_err());
        assert!(c.apply("[claude]\nblocked \"x\"").is_err());
        assert!(c.apply("[claude]\nblocked = \"x\" y").is_err());
        assert!(c.apply("[claude]\nreplace = maybe").is_err());
    }

    #[test]
    fn escapes_in_strings() {
        assert_eq!(parse_string(r#""a\"b\\c""#).unwrap(), "a\"b\\c");
        assert!(parse_string(r#""a\qb""#).is_err());
    }

    // Realistic screen excerpts (written by hand, see docs/AGENTS.md).

    #[test]
    fn claude_permission_dialog() {
        let c = PatternConfig::default();
        let screen = l(&[
            "● I am going to run the tests.",
            "╭──────────────────────────────────────────────╮",
            "│ Bash command                                 │",
            "│   cargo test -p termira-agent                     │",
            "│   Run the unit tests                         │",
            "│ Do you want to proceed?                      │",
            "│ ❯ 1. Yes                                     │",
            "│   2. Yes, and don't ask again for cargo test │",
            "│   3. No, and tell Claude what to do differently (esc) │",
            "╰──────────────────────────────────────────────╯",
        ]);
        let d = c.detect(AgentKind::ClaudeCode, &screen).unwrap();
        assert_eq!(d.state, AgentState::Blocked);
    }

    #[test]
    fn claude_working_and_idle() {
        let c = PatternConfig::default();
        let w = l(&["✻ Pondering… (12s · ↑ 1.2k tokens · esc to interrupt)", "╭─╮", "│ > │", "╰─╯"]);
        assert_eq!(c.detect(AgentKind::ClaudeCode, &w).unwrap().state, AgentState::Running);
        let i = l(&["● Terminé.", "╭─╮", "│ >  │", "╰─╯", "  ? for shortcuts"]);
        assert_eq!(c.detect(AgentKind::ClaudeCode, &i).unwrap().state, AgentState::Idle);
    }

    #[test]
    fn claude_api_error() {
        let c = PatternConfig::default();
        let s = l(&["  ⎿  API Error: 529 {\"type\":\"overloaded_error\"}", "API Error: 529 overloaded"]);
        assert_eq!(c.detect(AgentKind::ClaudeCode, &s).unwrap().state, AgentState::Error);
    }

    #[test]
    fn codex_approval() {
        let c = PatternConfig::default();
        let s = l(&[
            "  Would you like to run the following command?",
            "",
            "  $ rm -rf target/debug",
            "",
            "› 1. Yes, proceed (y)",
            "  2. Yes, and don't ask again for this command (a)",
            "  3. No, and tell Codex what to do differently (esc)",
        ]);
        assert_eq!(c.detect(AgentKind::Codex, &s).unwrap().state, AgentState::Blocked);
    }

    #[test]
    fn codex_working() {
        let c = PatternConfig::default();
        let s = l(&["• Editing src/lib.rs", "", "◦ Working (34s • esc to interrupt)"]);
        assert_eq!(c.detect(AgentKind::Codex, &s).unwrap().state, AgentState::Running);
    }

    #[test]
    fn gemini_confirmation_and_working() {
        let c = PatternConfig::default();
        let s = l(&[
            "│ ? Shell npm install  │",
            "│ Allow execution of: 'npm'? │",
            "│ ● 1. Allow once │",
            "│   2. Allow for this session │",
            "│   3. No, suggest changes (esc) │",
        ]);
        assert_eq!(c.detect(AgentKind::Gemini, &s).unwrap().state, AgentState::Blocked);
        let w = l(&["⠏ Thinking about the answer (esc to cancel, 7s)"]);
        assert_eq!(c.detect(AgentKind::Gemini, &w).unwrap().state, AgentState::Running);
    }

    #[test]
    fn opencode_permission() {
        let c = PatternConfig::default();
        let s = l(&["Permission required", "bash: git push origin main", "  Allow once   Allow always   Reject"]);
        assert_eq!(c.detect(AgentKind::OpenCode, &s).unwrap().state, AgentState::Blocked);
    }

    #[test]
    fn aider_states() {
        let c = PatternConfig::default();
        let s = l(&["src/main.rs", "Allow edits to file that has not been added to the chat?", "(Y)es/(N)o/(D)on't ask again [Yes]:"]);
        assert_eq!(c.detect(AgentKind::Aider, &s).unwrap().state, AgentState::Blocked);
        // Answered: the line keeps the reply, the agent is no longer blocked.
        let a = l(&["Create new file? (Y)es/(N)o [Yes]: y", "░█        Waiting for gpt-4o"]);
        assert_eq!(c.detect(AgentKind::Aider, &a).unwrap().state, AgentState::Running);
        let i = l(&["Tokens: 1.2k sent, 300 received.", "────────", "> "]);
        assert_eq!(c.detect(AgentKind::Aider, &i).unwrap().state, AgentState::Idle);
        let k = l(&["architect> "]);
        assert_eq!(c.detect(AgentKind::Aider, &k).unwrap().state, AgentState::Idle);
        let e = l(&["Empty response received from LLM. Check your provider account?"]);
        assert_eq!(c.detect(AgentKind::Aider, &e).unwrap().state, AgentState::Error);
    }

    #[test]
    fn generic_prompts_apply_to_every_agent() {
        let c = PatternConfig::default();
        let s = l(&["Overwrite existing file? [y/N]"]);
        assert_eq!(c.detect(AgentKind::Generic, &s).unwrap().state, AgentState::Blocked);
        assert_eq!(c.detect(AgentKind::Codex, &s).unwrap().state, AgentState::Blocked);
    }

    #[test]
    fn generic_traceback_is_error() {
        let c = PatternConfig::default();
        let s = l(&["Traceback (most recent call last):", "  File \"x.py\", line 1", "ValueError: boom"]);
        assert_eq!(c.detect(AgentKind::Generic, &s).unwrap().state, AgentState::Error);
    }

    #[test]
    fn nothing_detected_on_plain_output() {
        let c = PatternConfig::default();
        assert!(c.detect(AgentKind::ClaudeCode, &l(&["   Compiling termira-agent v0.1.0", "    Finished dev"])).is_none());
    }

    // Strings taken from the Codex / Gemini CLI source (see defaults.rs).

    #[test]
    fn codex_source_strings() {
        let c = PatternConfig::default();
        let d = |t: &str| c.detect(AgentKind::Codex, &l(&[t])).map(|d| d.state);
        assert_eq!(d("Would you like to grant these permissions?"), Some(AgentState::Blocked));
        assert_eq!(d("Working (1s • esc to interrupt)"), Some(AgentState::Running));
        assert_eq!(d("  100% context left"), Some(AgentState::Idle));
        assert_eq!(d("  ? for shortcuts                      87% context left"), Some(AgentState::Idle));
    }

    #[test]
    fn gemini_source_strings() {
        let c = PatternConfig::default();
        let d = |t: &str| c.detect(AgentKind::Gemini, &l(&[t])).map(|d| d.state);
        assert_eq!(d("│ >   Type your message or @path/to/file │"), Some(AgentState::Idle));
        assert_eq!(d("⠋ Thinking... (esc to cancel, 5s)"), Some(AgentState::Running));
        assert_eq!(d("(esc to cancel, 1m 2s)"), Some(AgentState::Running));
        assert_eq!(d("● 3. No, suggest changes (esc)"), Some(AgentState::Blocked));
        assert_eq!(d("Do you want to proceed?"), Some(AgentState::Blocked));
    }
}
