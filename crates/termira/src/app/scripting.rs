//! In-process script plugins (`[scripting]`, `.rhai` files): the runtime lives in `termira-plugin`; this file builds it from the
//! configuration, delivers the events (start, command end, title, bell) and applies the effects the scripts asked for.
//! A script never acts by itself: every effect is validated here (known action name, text without control characters).

use std::path::PathBuf;
use std::time::Duration;

use termira_blocks::{BlockStatus, Blocks};
use termira_config::Action;
use termira_plugin::{Effect, Event, Limits, Report, Runtime};

use super::App;

/// Directory of the plugins from the configuration (`scripting.dir`, default `<config dir>/plugins`).
pub(crate) fn plugin_dir(cfg: &termira_config::Config) -> PathBuf {
    if cfg.scripting.dir.is_empty() { termira_config::config_dir().join("plugins") } else { PathBuf::from(&cfg.scripting.dir) }
}

pub(crate) fn plugin_limits(cfg: &termira_config::Config) -> Limits {
    Limits { max_operations: u64::from(cfg.scripting.max_operations), timeout: Duration::from_millis(u64::from(cfg.scripting.timeout_ms)), ..Limits::default() }
}

impl App {
    /// Creates the runtime, loads the plugins and runs their `on_start`. Called once the window and the first pane exist.
    pub(crate) fn scripting_init(&mut self) {
        if !self.cfg.scripting.enabled || self.scripts.is_some() {
            return;
        }
        // Even when the directory does not exist yet: a plugin dropped in later is picked up by the periodic rescan.
        let dir = plugin_dir(&self.cfg);
        let mut rt = Runtime::new(plugin_limits(&self.cfg));
        let (fx, rep) = rt.load_dir(&dir);
        self.scripts = Some(rt);
        self.script_apply(None, fx, rep);
    }

    /// Delivers `ev` (raised in pane `id`) to the plugins that handle it.
    pub(crate) fn script_fire(&mut self, id: u64, ev: Event) {
        let Some(rt) = self.scripts.as_mut() else { return };
        let (fx, rep) = rt.fire(&ev);
        self.script_apply(Some(id), fx, rep);
    }

    /// Command end (OSC 133 D) of pane `id`, delivered once per command.
    pub(crate) fn script_command_end(&mut self, id: u64) {
        let probe = Event::CommandEnd { command: String::new(), ok: true, seconds: 0 };
        if !self.scripts.as_ref().is_some_and(|r| r.handles(&probe)) {
            return;
        }
        let Some(p) = self.panes.get_mut(&id) else { return };
        let found = {
            let t = p.session.term();
            let blocks = Blocks::new(&*t);
            let Some(b) = blocks.last_command().filter(|b| !matches!(b.status, BlockStatus::Running | BlockStatus::Editing)) else { return };
            if p.script_done == Some(b.id) {
                return;
            }
            let recent = b.end.is_some_and(|e| blocks.now_ms().saturating_sub(e.time_ms) < 5000);
            let ms = match (b.output, b.end) {
                (Some(o), Some(e)) if recent => e.time_ms.saturating_sub(o.time_ms),
                _ => 0,
            };
            (b.id, b.status, ms, blocks.command_text(b.id).unwrap_or_default(), recent)
        };
        p.script_done = Some(found.0);
        if !found.4 {
            return; // history (restored session), not a new end
        }
        let ok = matches!(found.1, BlockStatus::Succeeded | BlockStatus::Finished);
        let command = found.3.lines().next().unwrap_or("").to_string();
        self.script_fire(id, Event::CommandEnd { command, ok, seconds: (found.2 / 1000) as i64 });
    }

    /// Toast from a plugin, at most one every 3 seconds (a plugin cannot flood the window).
    fn script_toast(&mut self, text: String) {
        let now = std::time::Instant::now();
        if self.script_toast_at.is_some_and(|t| now.duration_since(t) < Duration::from_secs(3)) {
            return;
        }
        self.script_toast_at = Some(now);
        self.toast(text);
    }

    /// Applies the effects (validated again here) and reports the errors; errors never stop anything.
    fn script_apply(&mut self, pane: Option<u64>, effects: Vec<Effect>, reports: Vec<Report>) {
        let target = pane.or_else(|| self.focused_id());
        for e in effects {
            match e {
                Effect::Notify(m) => self.script_toast(m),
                Effect::Log(m) => {
                    if self.cli.debug > 0 {
                        eprintln!("termira: plugin: {m}");
                    }
                }
                Effect::Badge(t) => {
                    if let Some(p) = target.and_then(|id| self.panes.get_mut(&id)) {
                        p.plugin_badge = Some(t).filter(|t| !t.is_empty());
                    }
                    self.request_redraw();
                }
                Effect::SendText(t) => {
                    if !t.chars().any(termira_plugin::is_hostile)
                        && let Some(p) = target.and_then(|id| self.panes.get(&id)) {
                            p.session.write_str(&t);
                        }
                }
                // Second check, independent of the engine: only the allow-list, then a known action.
                Effect::Action(name) => match Action::parse(&name).filter(|_| termira_plugin::action_allowed(&name)) {
                    Some(a) => self.do_action(a),
                    None => eprintln!("termira: plugin: action `{name}` refused"),
                },
            }
        }
        if let Some(r) = reports.first() {
            let more = if reports.len() > 1 { format!(" (+{} more)", reports.len() - 1) } else { String::new() };
            self.script_toast(format!("{r}{more}"));
            for r in &reports {
                eprintln!("termira: {r}");
            }
        }
    }
}
