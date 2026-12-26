//! `[window.status_bar]`: one line of text for the focused pane, and the clock that keeps templates using `{time}` current.
//!
//! No timer runs unless a shown template uses `{time}` or `{date}` (then one wake-up per minute, or per `refresh_ms` when the
//! status bar shows it) or `{git_branch}` (a background read every 2 s, see `git_head`). Everything else follows the panes:
//! the bar is computed when the window is drawn, and a frame is asked for only when its text changes.

use std::time::{Duration, Instant};

use termira_config::keys::Bound;
use termira_config::template::{self, Span};
use termira_config::theme::Rgb;

use super::templates::CwdForm;
use super::App;

/// Longest text of one side given by `msg set-status` or a script, in characters.
pub const MAX_STATUS: usize = 512;

/// Milliseconds until the next local minute starts (when `{time}` changes), at least 1 ms.
fn ms_to_next_minute(now_ms: u64) -> u64 {
    60_000 - now_ms % 60_000
}

impl App {
    pub fn status_bar_visible(&self) -> bool {
        self.status_forced.unwrap_or(self.cfg.window.status_bar.enabled)
    }

    /// Texts of the status bar (left, right) for the focused pane: those set by `msg set-status` / a script, else the templates.
    pub fn status_text(&self) -> (String, String) {
        let (l, r) = self.status_line();
        (l.0, r.0)
    }

    /// Both sides with the place of each template variable in them (a text set by `msg set-status` or a script has none).
    pub fn status_line(&self) -> ((String, Vec<Span>), (String, Vec<Span>)) {
        let sb = &self.cfg.window.status_bar;
        let Some(id) = self.focused_id() else {
            return ((self.status_set.0.clone().unwrap_or_default(), vec![]), (self.status_set.1.clone().unwrap_or_default(), vec![]));
        };
        let side = |set: &Option<String>, tpl: &str| match set {
            Some(t) => (t.clone(), vec![]),
            None => template::expand_spans(tpl, |name| self.template_value(id, name, CwdForm::Full)),
        };
        (side(&self.status_set.0, &sb.left), side(&self.status_set.1, &sb.right))
    }

    /// Colours of the status bar (text, background) from `[window.status_bar]`, else the theme; `None` = derived from the theme.
    pub fn status_colors(&self, theme: &termira_config::Theme) -> (Option<Rgb>, Option<Rgb>) {
        let sb = &self.cfg.window.status_bar;
        (Rgb::parse(&sb.foreground).or(theme.status_bar_foreground), Rgb::parse(&sb.background).or(theme.status_bar_background))
    }

    /// Click on the text of template variable `var` in the status bar: what `[window.status_bar.on_click]` says for it,
    /// with the context of the focused pane (like a key binding).
    pub fn status_click(&mut self, var: &str) {
        let Some(act) = self.cfg.window.status_bar.on_click.get(var).cloned() else { return };
        match termira_config::keys::parse_binding(&act) {
            Ok(Bound::Action(a)) => self.do_action(a),
            Ok(Bound::Send(t)) => self.send_input(termira_cli::unescape(&t).as_bytes()),
            Ok(Bound::Run(c)) => self.run_plugin(&c),
            Ok(Bound::Spawn(c)) => self.run_cmd(crate::ui::Cmd::Run { command: c, cwd: None, profile: None, persistent: false }),
            Ok(Bound::SplitRight(c)) => self.split_run(false, c),
            Ok(Bound::SplitDown(c)) => self.split_run(true, c),
            Ok(Bound::Table(_) | Bound::Pop) => {}
            Err(e) => self.toast(format!("window.status_bar.on_click.{var}: {e}")),
        }
        self.request_redraw();
    }

    /// Sets the text of one or both sides (`None` leaves that side as it is, an empty text gives it back its template);
    /// cleaned and bounded like titles.
    pub fn set_status(&mut self, left: Option<&str>, right: Option<&str>) {
        let clip = |s: &str| -> Option<String> { Some(template::clean(s).chars().take(MAX_STATUS).collect::<String>()).filter(|s| !s.is_empty()) };
        if let Some(l) = left {
            self.status_set.0 = clip(l);
        }
        if let Some(r) = right {
            self.status_set.1 = clip(r);
        }
        self.request_redraw();
    }

    /// Back to the templates of the configuration.
    pub fn clear_status(&mut self) {
        self.status_set = (None, None);
        self.request_redraw();
    }

    pub fn toggle_status_bar(&mut self) {
        let cur = self.status_bar_visible();
        self.status_forced = Some(!cur);
        self.layout();
        self.request_redraw();
    }

    /// Templates shown right now (status bar, tab titles, pane titles of the active tab), to know which clocks are needed.
    fn shown_templates(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.status_bar_visible() {
            let sb = &self.cfg.window.status_bar;
            if self.status_set.0.is_none() {
                v.push(sb.left.clone());
            }
            if self.status_set.1.is_none() {
                v.push(sb.right.clone());
            }
        }
        if self.tab_bar_visible() && !self.cfg.window.tab_title_template.is_empty() {
            v.push(self.cfg.window.tab_title_template.clone());
        }
        if let Some(t) = self.ws.tabs.get(self.ws.active) {
            for id in t.panes() {
                if self.panes.get(&id).is_some_and(|p| p.custom_title.is_none()) {
                    v.push(self.profile_ref(id).title_template.clone());
                }
            }
        }
        if let Some(f) = self.focused_id() {
            // The window title is the focused pane's title.
            v.push(self.profile_ref(f).title_template.clone());
        }
        v
    }

    /// Timers of the templates; returns when to come back. Asks for a frame only when the shown minute changed.
    pub fn status_tick(&mut self, now: Instant) -> Option<Instant> {
        let shown = self.shown_templates();
        let uses = |var: &str| shown.iter().any(|t| template::uses(t, var));
        let (clock, git) = (uses("time") || uses("date"), uses("git_branch"));
        let mut next: Option<Instant> = None;
        if clock {
            let ms = self.now_ms();
            let minute = ms / 60_000;
            if minute != self.clock_minute {
                self.clock_minute = minute;
                self.request_redraw();
            }
            let mut wait = ms_to_next_minute(ms) + 5;
            if self.status_bar_visible() {
                wait = wait.min(u64::from(self.cfg.window.status_bar.refresh_ms.clamp(250, 60_000)));
            }
            next = Some(now + Duration::from_millis(wait));
        }
        if git {
            // Re-read the branch of every pane of the window in the background; an answer that changes it wakes the window.
            let dirs: Vec<_> = self.ws.all_panes().iter().filter_map(|id| self.panes.get(id).and_then(|p| p.session.cwd())).collect();
            let mut g = self.git.borrow_mut();
            for d in dirs {
                let _ = g.get(&d, now);
            }
            let t = now + Duration::from_secs(2);
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_minute() {
        assert_eq!(ms_to_next_minute(0), 60_000);
        assert_eq!(ms_to_next_minute(59_999), 1);
        assert_eq!(ms_to_next_minute(60_000), 60_000);
        assert_eq!(ms_to_next_minute(1_700_000_012_345), 27_655);
    }
}
