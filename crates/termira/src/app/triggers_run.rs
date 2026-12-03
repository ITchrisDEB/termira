//! Running triggers in the application: called on every pane `Wakeup`, it
//! watches new lines then runs the allowed actions (message, termira
//! action, static text, title, visual bell). Highlighting is drawn by the renderer.

use std::time::{Duration, Instant};

use termira_config::{TriggerAction, TriggerRule};

use super::triggers::render_message;
use super::state::{Captured, MAX_CAPTURED};
use super::App;
use crate::ui::{Overlay, Pending};

impl App {
    /// Watches the new lines of pane `id` (under the `Term` lock) and applies the rules.
    pub(crate) fn triggers_observe(&mut self, id: u64) {
        if self.cfg.triggers.is_empty() && self.triggers.is_idle() {
            return;
        }
        let warnings = self.triggers.sync(&self.cfg.triggers);
        self.triggers_warn(warnings);
        if self.cfg.triggers.is_empty() || !self.triggers.enabled {
            return;
        }
        let Some(p) = self.panes.get(&id) else { return };
        // The Wakeup event is coalesced until the pane is redrawn: it is rearmed
        // here so lines of background tabs are not missed.
        p.session.take_dirty();
        let (profile, skip) = (p.profile.clone(), p.req.restore_text.is_some());
        let scan = {
            let t = p.session.term();
            self.triggers.scan(id, &*t, &profile, skip, Instant::now())
        };
        if self.triggers.mark_count(id) > 0 {
            self.request_redraw();
        }
        self.triggers_warn(scan.warnings);
        for f in scan.fires {
            let Some(rule) = self.triggers.rule(f.rule).cloned() else { continue };
            self.trigger_fire(id, &rule, &f.matched, &f.line);
        }
        if self.panes.len() < 64 {
            let alive: std::collections::HashSet<u64> = self.panes.keys().copied().collect();
            self.triggers.retain_panes(|i| alive.contains(&i));
        }
    }

    fn triggers_warn(&mut self, warnings: Vec<String>) {
        for w in warnings {
            eprintln!("termira: {w}");
            self.toast(w);
        }
    }

    fn trigger_fire(&mut self, id: u64, rule: &TriggerRule, matched: &str, line: &str) {
        let background = self.ws.tabs.get(self.ws.active).is_none_or(|t| !t.root.contains(id));
        let msg = || render_message(rule.message.as_deref().unwrap_or(""), &rule.name, matched);
        match rule.action {
            TriggerAction::Highlight => {}
            TriggerAction::Notify => {
                if background && let Some(p) = self.panes.get_mut(&id) {
                    p.noticed = true;
                }
                // Never overwrite another overlay (prompt, confirmation...).
                if matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
                    self.toast(msg());
                }
            }
            TriggerAction::RunAction => {
                if let Some(a) = rule.run_action() {
                    self.do_action(a);
                }
            }
            TriggerAction::Send => {
                let text = termira_cli::unescape(rule.text.as_deref().unwrap_or(""));
                if rule.needs_confirm() {
                    if matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
                        let shown: String = text.chars().map(|c| if c.is_control() { '·' } else { c }).take(120).collect();
                        self.overlay = Overlay::Confirm {
                            message: format!("Trigger `{}` wants to send to pane {id}:\n{shown}", rule.name),
                            then: Pending::TriggerSend(id, text),
                        };
                        self.request_redraw();
                    }
                } else {
                    self.trigger_send(id, &text);
                }
            }
            TriggerAction::Title => {
                let t = msg();
                if let Some(p) = self.panes.get_mut(&id) {
                    p.custom_title = Some(t).filter(|s| !s.is_empty());
                }
                self.after_structure_change();
            }
            TriggerAction::Capture => self.capture_line(id, &rule.name, line),
            TriggerAction::Bell => {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.bell_until = Some(Instant::now() + Duration::from_millis(160));
                }
                self.request_redraw();
            }
        }
    }

    /// Writes the text into the pane, unless it is read-only or finished.
    pub(crate) fn trigger_send(&mut self, id: u64, text: &str) {
        if let Some(p) = self.panes.get(&id)
            && !p.readonly
            && p.exited.is_none()
            && !p.session.is_exited()
        {
            p.session.write(text.as_bytes());
        }
    }

    /// Keeps a line matched by a `capture` rule (bounded, same line not repeated back to back).
    pub(crate) fn capture_line(&mut self, pane: u64, rule: &str, line: &str) {
        let line: String = line.trim().chars().filter(|c| !c.is_control()).take(400).collect();
        if line.is_empty() || self.captured.back().is_some_and(|c| c.pane == pane && c.line == line) {
            return;
        }
        self.captured.push_back(Captured { pane, rule: rule.to_string(), line });
        while self.captured.len() > MAX_CAPTURED {
            self.captured.pop_front();
        }
    }

    /// Action `captured-outputs`: palette of captured lines, newest first; choosing one copies it.
    pub(crate) fn open_captured_outputs(&mut self) {
        let items: Vec<crate::ui::Item> = self
            .captured
            .iter()
            .rev()
            .map(|c| crate::ui::Item::new(c.line.clone(), format!("{} · pane {}", c.rule, c.pane), crate::ui::Cmd::CopyText(c.line.clone())))
            .collect();
        if items.is_empty() {
            self.toast("No captured output: add a [[triggers]] rule with action = \"capture\"");
            return;
        }
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Captured outputs".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    /// Action `toggle-triggers`.
    pub(super) fn toggle_triggers(&mut self) {
        self.triggers.enabled = !self.triggers.enabled;
        let state = if self.triggers.enabled { "enabled" } else { "disabled" };
        self.toast(format!("Triggers {state} ({} rule(s))", self.cfg.triggers.len()));
    }

    /// Pane highlights in grid coordinates.
    pub fn trigger_marks(&self, id: u64) -> Vec<(termira_term::search::Match, termira_config::theme::Rgb, termira_config::theme::Rgb)> {
        let Some(p) = self.panes.get(&id) else { return vec![] };
        let base = p.session.term().grid().scrolled_total as i64;
        self.triggers.marks(id, base)
    }
}
