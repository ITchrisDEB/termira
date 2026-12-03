//! Notification queue: real context, deduplication, focus rule,
//! rate limiting. Pure: display (desktop, tab bar) is the caller's job.

use crate::context::{format_duration, Context};
use crate::osc::{Occasion, RawNotice};
use crate::state::{AgentState, Source, StateChange};
use crate::text::{strip_controls, truncate_chars};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub pane: u64,
    pub state: AgentState,
    pub title: String,
    pub body: String,
    /// "Agent · pane · command · duration".
    pub context: String,
    pub command: Option<String>,
    pub duration_ms: u64,
    pub last_line: Option<String>,
    pub at_ms: u64,
    /// Must be shown only when the window is unfocused (OSC 99 `o=unfocused`).
    pub require_unfocused: bool,
}

#[derive(Debug, Clone)]
pub struct NotifyPolicy {
    /// Default rule: notify only when the window does not have focus.
    pub only_unfocused: bool,
    pub states: Vec<AgentState>,
    pub dedupe_ms: u64,
    /// A `Running` -> `Idle` transition (silence) counts as "done" if
    /// the turn lasted at least this long.
    pub idle_counts_after_ms: Option<u64>,
    pub max_per_minute: usize,
    pub capacity: usize,
}

impl Default for NotifyPolicy {
    fn default() -> Self {
        NotifyPolicy {
            only_unfocused: true,
            states: vec![AgentState::Blocked, AgentState::Error, AgentState::Done],
            dedupe_ms: 30_000,
            idle_counts_after_ms: Some(30_000),
            max_per_minute: 20,
            capacity: 64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Queued,
    /// Window focused.
    Focused,
    Duplicate,
    /// State not requested by the policy.
    FilteredState,
    RateLimited,
}

fn title_for(state: AgentState, ctx: &Context) -> String {
    let what = match state {
        AgentState::Blocked => "approval required",
        AgentState::Error => "error",
        AgentState::Done | AgentState::Idle => "done",
        AgentState::Running => "running",
    };
    format!("{}: {}", ctx.kind.label(), what)
}

/// Notification for a state change (None if the policy filters it out).
pub fn from_change(
    ctx: &Context,
    change: &StateChange,
    hook_text: Option<&str>,
    policy: &NotifyPolicy,
) -> Option<Notification> {
    let mut state = change.to;
    if state == AgentState::Idle {
        let long = policy
            .idle_counts_after_ms
            .is_some_and(|m| change.from == AgentState::Running && change.prev_duration_ms >= m);
        if !long {
            return None;
        }
        state = AgentState::Done;
    }
    if !policy.states.contains(&state) {
        return None;
    }
    let body = match (hook_text, &ctx.last_line) {
        (Some(h), _) if !h.trim().is_empty() && matches!(change.source, Source::Hook(_)) => {
            truncate_chars(strip_controls(h).trim(), 300)
        }
        (_, Some(l)) => l.clone(),
        _ => String::new(),
    };
    let duration_ms = if change.from == AgentState::Running { change.prev_duration_ms } else { ctx.elapsed_ms };
    let mut context = ctx.summary();
    if change.from == AgentState::Running {
        context = format!("{context} (turn: {})", format_duration(duration_ms));
    }
    Some(Notification {
        pane: ctx.pane,
        state,
        title: title_for(state, ctx),
        body,
        context,
        command: ctx.command.clone(),
        duration_ms,
        last_line: ctx.last_line.clone(),
        at_ms: change.at_ms,
        require_unfocused: false,
    })
}

/// Direct notification from a hook, with no state change (e.g. an informational
/// `msg notice`).
pub fn from_notice(ctx: &Context, n: &RawNotice, now: u64) -> Notification {
    let state = n.hint.unwrap_or(ctx.state);
    Notification {
        pane: ctx.pane,
        state,
        title: n.title.clone().unwrap_or_else(|| title_for(state, ctx)),
        body: n.text().to_string(),
        context: ctx.summary(),
        command: ctx.command.clone(),
        duration_ms: ctx.elapsed_ms,
        last_line: ctx.last_line.clone(),
        at_ms: now,
        require_unfocused: n.occasion != Occasion::Always,
    }
}

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

pub struct NotifyQueue {
    pub policy: NotifyPolicy,
    focused: bool,
    pending: VecDeque<Notification>,
    recent: Vec<(String, u64)>,
    sent: VecDeque<u64>,
}

impl NotifyQueue {
    pub fn new(policy: NotifyPolicy) -> Self {
        NotifyQueue { policy, focused: false, pending: VecDeque::new(), recent: Vec::new(), sent: VecDeque::new() }
    }

    pub fn set_window_focus(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn window_focused(&self) -> bool {
        self.focused
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn push(&mut self, n: Notification, now: u64) -> Verdict {
        if !self.policy.states.contains(&n.state) {
            return Verdict::FilteredState;
        }
        if (self.policy.only_unfocused || n.require_unfocused) && self.focused {
            return Verdict::Focused;
        }
        let dedupe = self.policy.dedupe_ms;
        self.recent.retain(|(_, t)| now.saturating_sub(*t) < dedupe);
        let text = if n.body.is_empty() { n.last_line.as_deref().unwrap_or("") } else { &n.body };
        let key = format!("{}|{}|{}", n.pane, n.state.id(), normalize(text));
        if self.recent.iter().any(|(k, _)| *k == key) {
            return Verdict::Duplicate;
        }
        while self.sent.front().is_some_and(|t| now.saturating_sub(*t) >= 60_000) {
            self.sent.pop_front();
        }
        if self.sent.len() >= self.policy.max_per_minute {
            return Verdict::RateLimited;
        }
        self.recent.push((key, now));
        self.sent.push_back(now);
        self.pending.push_back(n);
        while self.pending.len() > self.policy.capacity {
            self.pending.pop_front();
        }
        Verdict::Queued
    }

    /// Removes and returns the pending notifications.
    pub fn drain(&mut self) -> Vec<Notification> {
        self.pending.drain(..).collect()
    }

    /// A pane's notification becomes stale (the user has answered).
    pub fn retract_pane(&mut self, pane: u64) {
        self.pending.retain(|n| n.pane != pane);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::osc::Protocol;
    use crate::state::{AgentKind, PaneAgent};

    fn ctx(state: AgentState) -> Context {
        let mut a = PaneAgent::new(2, AgentKind::ClaudeCode, Some("claude".into()), 0);
        a.state = state;
        Context::build(&a, &["File written".to_string()], 90_000)
    }

    fn change(from: AgentState, to: AgentState, src: Source, prev: u64) -> StateChange {
        StateChange { from, to, at_ms: 90_000, source: src, prev_duration_ms: prev }
    }

    fn notif(pane: u64, state: AgentState, body: &str) -> Notification {
        Notification {
            pane,
            state,
            title: "t".into(),
            body: body.into(),
            context: "c".into(),
            command: None,
            duration_ms: 0,
            last_line: None,
            at_ms: 0,
            require_unfocused: false,
        }
    }

    #[test]
    fn blocked_notification_has_context() {
        let n = from_change(
            &ctx(AgentState::Blocked),
            &change(AgentState::Running, AgentState::Blocked, Source::Screen, 45_000),
            None,
            &NotifyPolicy::default(),
        )
        .unwrap();
        assert_eq!(n.title, "Claude Code: approval required");
        assert_eq!(n.body, "File written");
        assert_eq!(n.duration_ms, 45_000);
        assert!(n.context.contains("pane 2") && n.context.contains("turn: 45 s"));
    }

    #[test]
    fn hook_text_preferred_for_hook_changes() {
        let n = from_change(
            &ctx(AgentState::Blocked),
            &change(AgentState::Running, AgentState::Blocked, Source::Hook(Protocol::Osc9), 1000),
            Some("Claude needs your permission"),
            &NotifyPolicy::default(),
        )
        .unwrap();
        assert_eq!(n.body, "Claude needs your permission");
    }

    #[test]
    fn idle_after_long_turn_counts_as_done() {
        let p = NotifyPolicy::default();
        let c = ctx(AgentState::Idle);
        let long = change(AgentState::Running, AgentState::Idle, Source::Timer, 60_000);
        assert_eq!(from_change(&c, &long, None, &p).unwrap().state, AgentState::Done);
        let short = change(AgentState::Running, AgentState::Idle, Source::Timer, 5_000);
        assert!(from_change(&c, &short, None, &p).is_none());
    }

    #[test]
    fn running_is_not_notified() {
        let c = ctx(AgentState::Running);
        let ch = change(AgentState::Idle, AgentState::Running, Source::Screen, 10);
        assert!(from_change(&c, &ch, None, &NotifyPolicy::default()).is_none());
    }

    #[test]
    fn focus_rule() {
        let mut q = NotifyQueue::new(NotifyPolicy::default());
        q.set_window_focus(true);
        assert_eq!(q.push(notif(1, AgentState::Blocked, "a"), 0), Verdict::Focused);
        q.set_window_focus(false);
        assert_eq!(q.push(notif(1, AgentState::Blocked, "a"), 1), Verdict::Queued);
    }

    #[test]
    fn focus_rule_can_be_disabled() {
        let mut q = NotifyQueue::new(NotifyPolicy { only_unfocused: false, ..Default::default() });
        q.set_window_focus(true);
        assert_eq!(q.push(notif(1, AgentState::Done, "a"), 0), Verdict::Queued);
        let mut n = notif(1, AgentState::Done, "b");
        n.require_unfocused = true;
        assert_eq!(q.push(n, 1), Verdict::Focused);
    }

    #[test]
    fn dedupe_within_window_only() {
        let mut q = NotifyQueue::new(NotifyPolicy::default());
        assert_eq!(q.push(notif(1, AgentState::Done, "Done  !"), 0), Verdict::Queued);
        assert_eq!(q.push(notif(1, AgentState::Done, "done !"), 10_000), Verdict::Duplicate);
        assert_eq!(q.push(notif(2, AgentState::Done, "done !"), 10_000), Verdict::Queued);
        assert_eq!(q.push(notif(1, AgentState::Done, "done !"), 40_000), Verdict::Queued);
    }

    #[test]
    fn state_filter() {
        let mut q = NotifyQueue::new(NotifyPolicy::default());
        assert_eq!(q.push(notif(1, AgentState::Running, "x"), 0), Verdict::FilteredState);
    }

    #[test]
    fn rate_limit_and_capacity() {
        let mut q = NotifyQueue::new(NotifyPolicy { max_per_minute: 3, capacity: 2, ..Default::default() });
        for i in 0..3 {
            assert_eq!(q.push(notif(1, AgentState::Done, &format!("m{i}")), i), Verdict::Queued);
        }
        assert_eq!(q.push(notif(1, AgentState::Done, "m9"), 5), Verdict::RateLimited);
        assert_eq!(q.len(), 2);
        assert_eq!(q.push(notif(1, AgentState::Done, "m10"), 61_000), Verdict::Queued);
    }

    #[test]
    fn drain_and_retract() {
        let mut q = NotifyQueue::new(NotifyPolicy::default());
        q.push(notif(1, AgentState::Blocked, "a"), 0);
        q.push(notif(2, AgentState::Blocked, "b"), 0);
        q.retract_pane(1);
        let d = q.drain();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].pane, 2);
        assert!(q.is_empty());
    }

    #[test]
    fn from_notice_unfocused_occasion() {
        let mut n = RawNotice::simple(Protocol::Osc99, "ping");
        n.occasion = Occasion::Unfocused;
        let x = from_notice(&ctx(AgentState::Running), &n, 5);
        assert!(x.require_unfocused);
        assert_eq!(x.body, "ping");
    }
}
