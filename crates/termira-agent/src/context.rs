//! Real context of a notification: pane, command, duration, last
//! useful line.

use crate::state::{AgentKind, AgentState, PaneAgent};
use crate::text::{strip_controls, truncate_chars};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub pane: u64,
    pub kind: AgentKind,
    pub state: AgentState,
    pub command: Option<String>,
    /// Duration since the agent was started in the pane.
    pub elapsed_ms: u64,
    pub last_line: Option<String>,
}

impl Context {
    pub fn build(agent: &PaneAgent, lines: &[String], now: u64) -> Context {
        Context {
            pane: agent.pane,
            kind: agent.kind,
            state: agent.state,
            command: agent
                .command
                .as_deref()
                .map(|c| truncate_chars(strip_controls(c).trim(), 120)),
            elapsed_ms: now.saturating_sub(agent.started_ms),
            last_line: agent.last_line(lines),
        }
    }

    /// One readable line: "Claude Code · pane 3 · cargo test · 2 min 05 s".
    pub fn summary(&self) -> String {
        let mut s = format!("{} · pane {}", self.kind.label(), self.pane);
        if let Some(c) = &self.command {
            s.push_str(" · ");
            s.push_str(c);
        }
        s.push_str(" · ");
        s.push_str(&format_duration(self.elapsed_ms));
        s
    }
}

pub fn format_duration(ms: u64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min {:02} s", s / 60, s % 60)
    } else {
        format!("{} h {:02} min", s / 3600, (s % 3600) / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(format_duration(0), "0 s");
        assert_eq!(format_duration(59_999), "59 s");
        assert_eq!(format_duration(125_000), "2 min 05 s");
        assert_eq!(format_duration(3_720_000), "1 h 02 min");
    }

    #[test]
    fn build_and_summary() {
        let a = PaneAgent::new(3, AgentKind::Codex, Some("codex exec \x1b[31mfix".into()), 1_000);
        let lines = vec!["Patched 2 files".to_string(), "───".to_string()];
        let c = Context::build(&a, &lines, 126_000);
        assert_eq!(c.last_line.as_deref(), Some("Patched 2 files"));
        assert_eq!(c.command.as_deref(), Some("codex exec fix"));
        assert_eq!(c.summary(), "Codex CLI · pane 3 · codex exec fix · 2 min 05 s");
    }

    #[test]
    fn summary_without_command() {
        let a = PaneAgent::new(1, AgentKind::Generic, None, 0);
        let c = Context::build(&a, &[], 5_000);
        assert_eq!(c.summary(), "Agent · pane 1 · 5 s");
        assert!(c.last_line.is_none());
    }
}
