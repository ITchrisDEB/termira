//! Per-pane agent state model.

use crate::config::PatternConfig;
use crate::osc::{Protocol, RawNotice};
use crate::text::last_useful_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentKind {
    ClaudeCode,
    Codex,
    Gemini,
    OpenCode,
    Aider,
    Generic,
}

impl AgentKind {
    /// Identifier used in the pattern file.
    pub fn id(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "claude",
            AgentKind::Codex => "codex",
            AgentKind::Gemini => "gemini",
            AgentKind::OpenCode => "opencode",
            AgentKind::Aider => "aider",
            AgentKind::Generic => "generic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Claude Code",
            AgentKind::Codex => "Codex CLI",
            AgentKind::Gemini => "Gemini CLI",
            AgentKind::OpenCode => "OpenCode",
            AgentKind::Aider => "Aider",
            AgentKind::Generic => "Agent",
        }
    }

    pub fn from_id(s: &str) -> Option<AgentKind> {
        Some(match s.trim().to_lowercase().as_str() {
            "claude" | "claude-code" | "claudecode" => AgentKind::ClaudeCode,
            "codex" => AgentKind::Codex,
            "gemini" => AgentKind::Gemini,
            "opencode" => AgentKind::OpenCode,
            // PyPI distribution `aider-chat`, console script `aider` (pyproject.toml of Aider-AI/aider).
            "aider" | "aider-chat" => AgentKind::Aider,
            "generic" | "generique" => AgentKind::Generic,
            _ => return None,
        })
    }

    /// Guesses the agent from a command line (first words, ignoring
    /// `env VAR=x`, `npx`, `node`, `bunx`…).
    /// Looks for a known agent in the first words of a command line: the program name (`claude`),
    /// or a script launched by an interpreter (`sh /path/claude`, `node …/claude-code/cli.js`). `None` if none.
    pub fn detect(cmd: &str) -> Option<AgentKind> {
        for tok in cmd.split_whitespace().take(8) {
            let lower = tok.to_lowercase();
            let base = lower.rsplit('/').next().unwrap_or(&lower);
            let base = base.trim_end_matches(".js");
            if let Some(k) = Self::from_id(base).filter(|k| *k != AgentKind::Generic) {
                return Some(k);
            }
            for (needle, k) in [("claude-code", AgentKind::ClaudeCode), ("@openai/codex", AgentKind::Codex), ("gemini-cli", AgentKind::Gemini), ("opencode", AgentKind::OpenCode), ("aider-chat", AgentKind::Aider)] {
                if lower.contains(needle) {
                    return Some(k);
                }
            }
        }
        None
    }

    pub fn from_command(cmd: &str) -> AgentKind {
        for tok in cmd.split_whitespace().take(6) {
            if tok.contains('=') || tok.starts_with('-') {
                continue;
            }
            let base = tok.rsplit('/').next().unwrap_or(tok);
            let base = base.trim_end_matches(".js").trim_end_matches(".exe");
            if matches!(base, "env" | "npx" | "node" | "bunx" | "pnpm" | "dlx" | "exec" | "python" | "python3" | "uv" | "uvx" | "pipx" | "run") {
                continue;
            }
            if let Some(k) = Self::from_id(base) {
                if k != AgentKind::Generic {
                    return k;
                }
            }
            if base.starts_with("@anthropic-ai") || base.starts_with("@openai") {
                continue;
            }
            return AgentKind::Generic;
        }
        AgentKind::Generic
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentState {
    /// The agent is working.
    Running,
    /// Waiting for approval or a reply from the user.
    Blocked,
    /// Idle (ready for a new instruction).
    Idle,
    /// Task finished (success).
    Done,
    /// Error.
    Error,
}

impl AgentState {
    pub fn id(self) -> &'static str {
        match self {
            AgentState::Running => "running",
            AgentState::Blocked => "blocked",
            AgentState::Idle => "idle",
            AgentState::Done => "done",
            AgentState::Error => "error",
        }
    }

    pub fn from_id(s: &str) -> Option<AgentState> {
        Some(match s.trim().to_lowercase().as_str() {
            "running" | "en_cours" | "busy" => AgentState::Running,
            "blocked" | "bloque" | "waiting" | "attente" => AgentState::Blocked,
            "idle" | "inactif" => AgentState::Idle,
            "done" | "termine" | "finished" => AgentState::Done,
            "error" | "erreur" => AgentState::Error,
            _ => return None,
        })
    }
}

/// Origin of a state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Screen,
    Hook(Protocol),
    Timer,
    Exit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateChange {
    pub from: AgentState,
    pub to: AgentState,
    pub at_ms: u64,
    pub source: Source,
    /// Time spent in the state that was left.
    pub prev_duration_ms: u64,
}

#[derive(Debug, Clone)]
pub struct PaneAgent {
    pub pane: u64,
    pub kind: AgentKind,
    pub command: Option<String>,
    pub state: AgentState,
    pub started_ms: u64,
    pub state_since_ms: u64,
    pub last_output_ms: u64,
    pub exit_code: Option<i32>,
    pub exited: bool,
    /// Last note from a hook (body), sanitized.
    pub last_hook_text: Option<String>,
}

impl PaneAgent {
    pub fn new(pane: u64, kind: AgentKind, command: Option<String>, now: u64) -> Self {
        PaneAgent {
            pane,
            kind,
            command,
            state: AgentState::Idle,
            started_ms: now,
            state_since_ms: now,
            last_output_ms: now,
            exit_code: None,
            exited: false,
            last_hook_text: None,
        }
    }

    pub fn set_state(&mut self, to: AgentState, now: u64, source: Source) -> Option<StateChange> {
        if self.exited || self.state == to {
            return None;
        }
        let ch = StateChange {
            from: self.state,
            to,
            at_ms: now,
            source,
            prev_duration_ms: now.saturating_sub(self.state_since_ms),
        };
        self.state = to;
        self.state_since_ms = now;
        Some(ch)
    }

    /// Bytes arrived (records activity only).
    pub fn note_output(&mut self, now: u64) {
        self.last_output_ms = now;
    }

    /// Analysis of the visible output.
    pub fn observe_screen(
        &mut self,
        cfg: &PatternConfig,
        lines: &[String],
        now: u64,
    ) -> Option<StateChange> {
        match cfg.detect(self.kind, lines) {
            Some(d) => self.set_state(d.state, now, Source::Screen),
            None if self.state == AgentState::Blocked
                && self.last_output_ms > self.state_since_ms =>
            {
                // The question has left the screen: the user has answered.
                self.set_state(AgentState::Running, now, Source::Screen)
            }
            None => None,
        }
    }

    /// Notification declared by the agent (OSC or `msg notice`).
    pub fn observe_notice(&mut self, n: &RawNotice, now: u64) -> Option<StateChange> {
        self.last_hook_text = Some(n.text().to_string());
        let to = n.hint.or_else(|| classify_text(n.text()))?;
        self.set_state(to, now, Source::Hook(n.protocol))
    }

    /// Switches to `Idle` if nothing has been written for `idle_after_ms`.
    pub fn tick(&mut self, now: u64, idle_after_ms: u64) -> Option<StateChange> {
        if self.state == AgentState::Running
            && now.saturating_sub(self.last_output_ms) >= idle_after_ms
        {
            return self.set_state(AgentState::Idle, now, Source::Timer);
        }
        None
    }

    /// Process exit: final state.
    pub fn process_exited(&mut self, code: Option<i32>, now: u64) -> Option<StateChange> {
        let to = if code == Some(0) { AgentState::Done } else { AgentState::Error };
        let ch = self.set_state(to, now, Source::Exit);
        self.exit_code = code;
        self.exited = true;
        ch
    }

    pub fn last_line(&self, lines: &[String]) -> Option<String> {
        last_useful_line(lines)
    }
}

/// Classifies an agent notification's text (keywords, FR/EN).
pub fn classify_text(t: &str) -> Option<AgentState> {
    let l = t.to_lowercase();
    let has = |ws: &[&str]| ws.iter().any(|w| l.contains(w));
    if has(&["permission", "approve", "approval", "confirm", "needs your", "waiting for", "attention", "validation"]) {
        Some(AgentState::Blocked)
    } else if has(&["error", "failed", "erreur", "échec"]) {
        Some(AgentState::Error)
    } else if has(&["complete", "finished", "done", "ready", "terminé", "turn-complete"]) {
        Some(AgentState::Done)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_finds_agents_behind_interpreters() {
        assert_eq!(AgentKind::detect("claude --resume"), Some(AgentKind::ClaudeCode));
        assert_eq!(AgentKind::detect("/bin/sh /tmp/bin/claude"), Some(AgentKind::ClaudeCode));
        assert_eq!(AgentKind::detect("node /usr/lib/node_modules/@anthropic-ai/claude-code/cli.js"), Some(AgentKind::ClaudeCode));
        assert_eq!(AgentKind::detect("node /x/node_modules/@openai/codex/bin/codex.js"), Some(AgentKind::Codex));
        assert_eq!(AgentKind::detect("gemini"), Some(AgentKind::Gemini));
        assert_eq!(AgentKind::detect("vim notes.txt"), None);
        assert_eq!(AgentKind::detect("bash"), None);
        assert_eq!(AgentKind::detect(""), None);
    }

    fn notice(body: &str) -> RawNotice {
        RawNotice::simple(Protocol::Osc9, body)
    }

    #[test]
    fn kind_from_command() {
        assert_eq!(AgentKind::from_command("claude --resume"), AgentKind::ClaudeCode);
        assert_eq!(AgentKind::from_command("/usr/bin/codex exec x"), AgentKind::Codex);
        assert_eq!(AgentKind::from_command("env FOO=1 gemini"), AgentKind::Gemini);
        assert_eq!(AgentKind::from_command("npx opencode"), AgentKind::OpenCode);
        assert_eq!(AgentKind::from_command("python3 /home/u/.local/bin/aider --model x"), AgentKind::Aider);
        assert_eq!(AgentKind::from_command("uvx aider-chat"), AgentKind::Aider);
        assert_eq!(AgentKind::detect("/usr/bin/python3 /home/u/.local/bin/aider"), Some(AgentKind::Aider));
        assert_eq!(AgentKind::from_command("goose"), AgentKind::Generic);
        assert_eq!(AgentKind::from_command(""), AgentKind::Generic);
    }

    #[test]
    fn ids_roundtrip() {
        for s in [AgentState::Running, AgentState::Blocked, AgentState::Idle, AgentState::Done, AgentState::Error] {
            assert_eq!(AgentState::from_id(s.id()), Some(s));
        }
        assert_eq!(AgentState::from_id("nope"), None);
        assert_eq!(AgentKind::from_id("Claude"), Some(AgentKind::ClaudeCode));
    }

    #[test]
    fn set_state_tracks_duration() {
        let mut a = PaneAgent::new(1, AgentKind::Generic, None, 1000);
        let c = a.set_state(AgentState::Running, 1500, Source::Screen).unwrap();
        assert_eq!(c.prev_duration_ms, 500);
        assert!(a.set_state(AgentState::Running, 1600, Source::Screen).is_none());
    }

    #[test]
    fn tick_goes_idle_after_silence() {
        let mut a = PaneAgent::new(1, AgentKind::Generic, None, 0);
        a.set_state(AgentState::Running, 10, Source::Screen);
        a.note_output(100);
        assert!(a.tick(2000, 5000).is_none());
        let c = a.tick(5200, 5000).unwrap();
        assert_eq!((c.to, c.source), (AgentState::Idle, Source::Timer));
    }

    #[test]
    fn exit_is_final() {
        let mut a = PaneAgent::new(1, AgentKind::Generic, None, 0);
        a.set_state(AgentState::Running, 1, Source::Screen);
        let c = a.process_exited(Some(2), 50).unwrap();
        assert_eq!(c.to, AgentState::Error);
        assert!(a.set_state(AgentState::Running, 60, Source::Screen).is_none());
        let mut b = PaneAgent::new(2, AgentKind::Generic, None, 0);
        assert_eq!(b.process_exited(Some(0), 5).unwrap().to, AgentState::Done);
        assert_eq!(b.state, AgentState::Done);
    }

    #[test]
    fn notice_classification() {
        let mut a = PaneAgent::new(1, AgentKind::ClaudeCode, None, 0);
        let c = a.observe_notice(&notice("Claude needs your permission to use Bash"), 10).unwrap();
        assert_eq!(c.to, AgentState::Blocked);
        assert_eq!(c.source, Source::Hook(Protocol::Osc9));
        let c = a.observe_notice(&notice("Task complete"), 20).unwrap();
        assert_eq!(c.to, AgentState::Done);
        assert!(a.observe_notice(&notice("hello"), 30).is_none());
        assert_eq!(a.last_hook_text.as_deref(), Some("hello"));
    }

    #[test]
    fn notice_hint_wins() {
        let mut a = PaneAgent::new(1, AgentKind::Generic, None, 0);
        let mut n = notice("whatever");
        n.hint = Some(AgentState::Error);
        assert_eq!(a.observe_notice(&n, 5).unwrap().to, AgentState::Error);
    }

    #[test]
    fn blocked_resolves_when_prompt_disappears() {
        let cfg = PatternConfig::default();
        let mut a = PaneAgent::new(1, AgentKind::ClaudeCode, None, 0);
        let dlg: Vec<String> = vec!["Do you want to proceed?".into(), "❯ 1. Yes".into()];
        assert_eq!(a.observe_screen(&cfg, &dlg, 10).unwrap().to, AgentState::Blocked);
        // no new output: stays blocked
        assert!(a.observe_screen(&cfg, &["nothing".to_string()], 20).is_none());
        a.note_output(30);
        let c = a.observe_screen(&cfg, &["Running tests".to_string()], 40).unwrap();
        assert_eq!(c.to, AgentState::Running);
    }
}
