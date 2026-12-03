//! Tracking of command-line agents (Claude Code, Codex, Gemini, OpenCode) in the panes.
//! Everything is opt-in (`[agents] enabled = true`). A pane is tracked when its foreground is a known
//! agent; its state (running, waiting, idle, done, error) comes from analysing the visible screen and from
//! `termira msg notice --state`. What the agent writes is untrusted data: it is analysed and
//! shown sanitised, never executed. No network, no telemetry.
//! Not done yet: reading OSC 9/99/777 emitted by the agent, a fixed sidebar (this is an overlay
//! list), git worktrees per task.

use std::collections::{HashMap, VecDeque};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use termira_agent::config::PatternConfig;
use termira_agent::context::{Context, format_duration};
use termira_agent::notify::{self, Notification, NotifyPolicy, NotifyQueue};
use termira_agent::osc::{OscEvent, OscParser, RawNotice};
use termira_agent::state::{AgentKind, AgentState, PaneAgent, StateChange};
use termira_blocks::Blocks;

use super::App;
use crate::ui::{AgentRow, Overlay, Pending};

/// Screen lines analysed on each pass.
const SCREEN_LINES: usize = 40;

pub struct AgentTracker {
    epoch: Instant,
    agents: HashMap<u64, PaneAgent>,
    patterns: PatternConfig,
    queue: NotifyQueue,
    scanned: HashMap<u64, Instant>,
    /// Settings with which `patterns` and `queue` were built.
    built_for: Option<termira_config::agents::Agents>,
    /// OSC 9/99/777 parser per pane (OSC 99 sometimes arrives in several pieces).
    osc: HashMap<u64, OscParser>,
    /// Times of the last OSC notifications per pane (rate limiting).
    osc_times: HashMap<u64, VecDeque<Instant>>,
    /// Panes living in the mux daemon: last probe of their shell's descendants, and the agent command found.
    mux_probed: HashMap<u64, Instant>,
    mux_cmd: HashMap<u64, Option<String>>,
}

impl Default for AgentTracker {
    fn default() -> Self {
        AgentTracker {
            epoch: Instant::now(),
            agents: HashMap::new(),
            patterns: PatternConfig::default(),
            queue: NotifyQueue::new(NotifyPolicy::default()),
            scanned: HashMap::new(),
            built_for: None,
            osc: HashMap::new(),
            osc_times: HashMap::new(),
            mux_probed: HashMap::new(),
            mux_cmd: HashMap::new(),
        }
    }
}

impl AgentTracker {
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }
}

impl App {
    /// State of a pane's agent, for the title badge.
    pub(crate) fn agent_state(&self, id: u64) -> Option<AgentState> {
        if !self.cfg.agents.enabled {
            return None;
        }
        self.agents.agents.get(&id).filter(|a| !a.exited).map(|a| a.state)
    }

    /// `type:state` of a pane's agent, for `msg list`.
    pub(crate) fn agent_label(&self, id: u64) -> Option<String> {
        let a = self.agents.agents.get(&id).filter(|a| !a.exited && self.cfg.agents.enabled)?;
        Some(format!("{}:{}", a.kind.id(), a.state.id()))
    }

    /// Rebuilds patterns and the notification policy when `[agents]` has changed.
    fn agents_sync(&mut self) {
        if self.agents.built_for.as_ref() == Some(&self.cfg.agents) {
            return;
        }
        let a = self.cfg.agents.clone();
        let mut patterns = PatternConfig::default();
        if !a.patterns_file.is_empty() {
            match std::fs::read_to_string(&a.patterns_file) {
                Ok(t) => {
                    if let Err(e) = patterns.apply(&t) {
                        self.toast(format!("agents.patterns_file: {e}"));
                    }
                }
                Err(e) => self.toast(format!("agents.patterns_file: {e}")),
            }
        }
        self.agents.patterns = patterns;
        self.agents.queue = NotifyQueue::new(NotifyPolicy { only_unfocused: !a.notify_focused_pane, ..NotifyPolicy::default() });
        self.agents.built_for = Some(a);
    }

    fn screen_lines(&self, id: u64) -> Vec<String> {
        self.panes.get(&id).map(|p| p.session.all_text(Some(SCREEN_LINES)).lines().map(str::to_string).collect()).unwrap_or_default()
    }

    /// Called on every pane `Wakeup`.
    pub(crate) fn agents_observe(&mut self, id: u64) {
        if !self.cfg.agents.enabled {
            return;
        }
        self.agents_sync();
        let now = self.agents.now_ms();
        let Some(p) = self.panes.get(&id) else { return };
        let mut cmd = p.session.foreground_cmdline();
        if cmd.is_none() && self.cfg.general.persistence == termira_config::PersistenceBackend::Mux {
            // Pane living in the multiplexer daemon: look at the programs under its shell (at most once a second).
            if let (Some(name), Some(hub)) = (p.session.keeper_name(), self.mux.as_ref())
                && self.agents.mux_probed.get(&id).is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
            {
                let found = hub.descendant_cmdlines(name).into_iter().find(|l| AgentKind::detect(l).is_some());
                self.agents.mux_probed.insert(id, std::time::Instant::now());
                self.agents.mux_cmd.insert(id, found);
            }
            cmd = self.agents.mux_cmd.get(&id).cloned().flatten();
        }
        let kind = cmd.as_deref().and_then(AgentKind::detect);
        let known = self.agents.agents.contains_key(&id);
        match (kind, known) {
            (Some(k), false) => {
                self.agents.agents.insert(id, PaneAgent::new(id, k, cmd, now));
            }
            (None, true) => {
                // Left the agent (an agent declared by `msg notice` without a command stays tracked).
                if self.agents.agents.get(&id).is_some_and(|a| a.kind != AgentKind::Generic) {
                    self.agents.agents.remove(&id);
                    self.agents.queue.retract_pane(id);
                    self.request_redraw();
                }
                return;
            }
            (None, false) => return,
            _ => {}
        }
        let every = Duration::from_millis(u64::from(self.cfg.agents.scan_interval_ms));
        if self.agents.scanned.get(&id).is_some_and(|t| t.elapsed() < every) {
            if let Some(a) = self.agents.agents.get_mut(&id) {
                a.note_output(now);
            }
            return;
        }
        self.agents.scanned.insert(id, Instant::now());
        let lines = self.screen_lines(id);
        let change = {
            let AgentTracker { agents, patterns, .. } = &mut self.agents;
            let Some(a) = agents.get_mut(&id) else { return };
            a.note_output(now);
            a.observe_screen(patterns, &lines, now)
        };
        if let Some(ch) = change {
            self.agent_changed(id, &ch, None, &lines);
        }
    }

    /// A periodic re-evaluation: idle state and pending notifications. Returns the time of the next pass.
    pub(crate) fn agents_tick(&mut self, now: Instant) -> Option<Instant> {
        if !self.cfg.agents.enabled || self.agents.agents.is_empty() && self.agents.queue.is_empty() {
            return None;
        }
        let ms = self.agents.now_ms();
        let idle = u64::from(self.cfg.agents.idle_after_ms);
        let ids: Vec<u64> = self.agents.agents.keys().copied().collect();
        for id in ids {
            if !self.panes.contains_key(&id) {
                self.agents.agents.remove(&id);
                self.agents.scanned.remove(&id);
                self.agents.queue.retract_pane(id);
                continue;
            }
            let change = self.agents.agents.get_mut(&id).and_then(|a| a.tick(ms, idle));
            if let Some(ch) = change {
                let lines = self.screen_lines(id);
                self.agent_changed(id, &ch, None, &lines);
            }
        }
        self.agents_flush();
        if self.agents.agents.is_empty() {
            return None;
        }
        // Refresh the sidebar (elapsed times) once a second, not on every event-loop iteration.
        if self.sidebar_on && now >= self.agents_sidebar_next {
            self.agents_sidebar_next = now + Duration::from_millis(1000);
            self.request_redraw();
        }
        Some(if self.sidebar_on { self.agents_sidebar_next } else { now + Duration::from_millis(1000) })
    }

    /// An agent changed state: badge, mark on the tab, possible notification.
    fn agent_changed(&mut self, id: u64, ch: &StateChange, hook_text: Option<&str>, lines: &[String]) {
        let ms = self.agents.now_ms();
        let Some(a) = self.agents.agents.get(&id) else { return };
        let ctx = Context::build(a, lines, ms);
        let state = ch.to;
        let at_focus = self.focused && self.focused_id() == Some(id);
        if matches!(state, AgentState::Blocked | AgentState::Error | AgentState::Done)
            && !at_focus
            && let Some(p) = self.panes.get_mut(&id)
        {
            p.noticed = true;
        }
        if state == AgentState::Running {
            self.agents.queue.retract_pane(id);
        }
        self.agents.queue.set_window_focus(at_focus);
        if let Some(n) = notify::from_change(&ctx, ch, hook_text, &self.agents.queue.policy) {
            self.agents.queue.push(n, ms);
        }
        self.agents_flush();
        self.request_redraw();
    }

    /// Sends pending notifications: desktop (`notify-send`) or a message in the window.
    fn agents_flush(&mut self) {
        for n in self.agents.queue.drain() {
            self.agent_notify(&n);
        }
    }

    fn agent_notify(&mut self, n: &Notification) {
        let body = if n.body.is_empty() { n.context.clone() } else { format!("{}\n{}", n.body, n.context) };
        if self.cfg.agents.desktop_notifications && !self.focused {
            // No shell: arguments passed as-is, output ignored.
            let _ = Command::new("notify-send").args(["-a", "termira", &n.title, &body]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        } else if matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            self.toast(n.title.clone());
        }
    }

    /// OSC 9, 99 or 777 notification emitted by a program of pane `id`. Limited to 20 per minute and per
    /// pane; the text is sanitised. With `[agents] enabled = true` it feeds agent tracking;
    /// otherwise it only marks the tab and shows a message.
    pub(crate) fn osc_notify(&mut self, id: u64, body: &[u8]) {
        // OSC 99 capability query: the program expects a reply on the pty (that is how it detects support).
        if let Some(reply) = termira_agent::osc::osc99_query_reply(body) {
            if let Some(p) = self.panes.get(&id) {
                p.session.write_str(&reply);
            }
            return;
        }
        let times = self.agents.osc_times.entry(id).or_default();
        let now = Instant::now();
        while times.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60)) {
            times.pop_front();
        }
        if times.len() >= 20 {
            return;
        }
        times.push_back(now);
        let Some(OscEvent::Notify(mut n)) = self.agents.osc.entry(id).or_default().parse(body) else { return };
        n.title = n.title.map(|t| termira_agent::text::truncate_chars(termira_agent::text::strip_controls(&t).trim(), 120));
        n.body = termira_agent::text::truncate_chars(termira_agent::text::strip_controls(&n.body).trim(), 300);
        if self.cfg.agents.enabled {
            return self.agent_notice(id, n);
        }
        let at_focus = self.focused && self.focused_id() == Some(id);
        if let Some(p) = self.panes.get_mut(&id).filter(|_| !at_focus) {
            p.noticed = true;
        }
        let text = [n.title.as_deref().unwrap_or(""), n.body.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(": ");
        if !text.is_empty() && matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            self.toast(text);
        }
        self.request_redraw();
    }

    /// `termira msg notice`: an agent or a script declares its state.
    pub(crate) fn agent_notice(&mut self, id: u64, n: RawNotice) {
        if !self.cfg.agents.enabled {
            return;
        }
        self.agents_sync();
        let ms = self.agents.now_ms();
        let cmd = self.panes.get(&id).and_then(|p| p.session.foreground_cmdline());
        let lines = self.screen_lines(id);
        let change = {
            let a = self.agents.agents.entry(id).or_insert_with(|| PaneAgent::new(id, AgentKind::Generic, cmd.clone(), ms));
            a.observe_notice(&n, ms)
        };
        match change {
            Some(ch) => self.agent_changed(id, &ch, Some(n.text()), &lines),
            None if !n.text().is_empty() || n.title.is_some() => {
                if let Some(a) = self.agents.agents.get(&id) {
                    let ctx = Context::build(a, &lines, ms);
                    let at_focus = self.focused && self.focused_id() == Some(id);
                    self.agents.queue.set_window_focus(at_focus);
                    self.agents.queue.push(notify::from_notice(&ctx, &n, ms), ms);
                    self.agents_flush();
                }
            }
            None => {}
        }
        self.request_redraw();
    }

    /// Sidebar rows: the tracked agents, by tab then by pane.
    pub(crate) fn agent_rows(&self) -> Vec<AgentRow> {
        if !self.cfg.agents.enabled {
            return Vec::new();
        }
        let ms = self.agents.now_ms();
        let mut rows: Vec<AgentRow> = self
            .agents
            .agents
            .values()
            .filter(|a| !a.exited && self.panes.contains_key(&a.pane))
            .map(|a| AgentRow {
                pane: a.pane,
                tab: self.ws.find(a.pane).unwrap_or(0),
                agent: a.kind.label().to_string(),
                state: a.state,
                since: format_duration(ms.saturating_sub(a.state_since_ms)),
            })
            .collect();
        rows.sort_by_key(|r| (r.tab, r.pane));
        rows
    }

    /// `toggle-agent-sidebar` action: shows or hides the fixed sidebar.
    pub(crate) fn agents_toggle_list(&mut self) {
        if !self.cfg.agents.enabled {
            self.toast("Agents are off: set [agents] enabled = true");
            return;
        }
        self.sidebar_on = !self.sidebar_on;
        self.layout();
    }

    /// `send-block-to-agent` action: previews the last command block of the active pane and, after
    /// confirmation, **types** it into an agent's pane, never pressing Enter.
    pub(crate) fn send_block_to_agent(&mut self) {
        if !self.cfg.agents.enabled {
            return self.toast("Agents are off: set [agents] enabled = true");
        }
        let Some(from) = self.focused_id() else { return };
        let target = self.agents.agents.values().filter(|a| !a.exited && a.pane != from).map(|a| a.pane).min();
        let Some(target) = target else { return self.toast("No agent pane to send to") };
        let text = self.panes.get(&from).and_then(|p| {
            let t = p.session.term();
            let blocks = Blocks::new(&*t);
            let id = blocks.last_command()?.id;
            let o = termira_blocks::ExportOptions { include_output: true, max_output_lines: Some(80), include_meta: false, include_notes: false };
            blocks.export_markdown(id, Some(&p.block_book), &o).ok()
        });
        let Some(text) = text else { return self.toast("No command block: enable the shell integration") };
        let text = termira_agent::text::strip_controls(&text);
        let lines: Vec<&str> = text.lines().collect();
        let preview: String = lines.iter().take(8).copied().collect::<Vec<_>>().join("\n");
        let more = if lines.len() > 8 { format!("\n… {} more line(s)", lines.len() - 8) } else { String::new() };
        let who = self.agents.agents.get(&target).map(|a| a.kind.label()).unwrap_or("agent");
        self.overlay = Overlay::Confirm {
            message: format!("Type this block into {who} (pane {target})? It is not run.\n{preview}{more}"),
            then: Pending::SendToAgent(target, text),
        };
        self.request_redraw();
    }

    /// "Yes" answer to the confirmation: the text is pasted (bracketed paste if the program supports it).
    pub(crate) fn send_to_agent_confirmed(&mut self, id: u64, text: &str) {
        if let Some(p) = self.panes.get(&id).filter(|p| !p.readonly && p.exited.is_none()) {
            let mode = p.session.mode();
            p.session.write(&termira_term::input::paste_bytes(text, mode));
        }
    }
}
