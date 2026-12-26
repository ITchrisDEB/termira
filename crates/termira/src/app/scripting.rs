//! In-process script plugins (`[scripting]`, `.rhai` files): the runtime lives in `termira-plugin`; this file builds it from the
//! configuration, delivers the events (start, command end, title, bell, panes opened and closed, focus, tab, directory, ssh,
//! output lines) and applies the effects the scripts asked for.
//! A script never acts by itself: every effect is validated here (known action name, text without control characters,
//! existing profile or layout).
//!
//! Plugins attached to panes (`profiles.*.scripts`, `termira msg script-attach`) only get the events of those panes; the others
//! get the events of every pane, like kitty's global watchers.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use termira_blocks::{BlockStatus, Blocks};
use termira_config::Action;
use termira_plugin::{Effect, Event, Limits, PaneContext, Report, Runtime};
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line};
use termira_term::term::TermMode;
use termira_term::term::cell::Flags;

use super::App;

/// What the plugins already know of one pane.
#[derive(Debug, Default, Clone)]
pub struct ScriptPane {
    /// Last directory given to `on_cwd`.
    pub cwd: Option<String>,
    /// Current `ssh` target (user, host) given to `on_ssh`.
    pub ssh: Option<(String, String)>,
    pub ssh_checked: Option<Instant>,
    pub ssh_pending: bool,
    /// Absolute number of the next output line to give to `on_output_line`.
    pub line_next: Option<i64>,
    /// Plugins attached by `termira msg script-attach` (on top of the profile's `scripts`).
    pub attached: Vec<String>,
}

/// Window-level state of the script events.
#[derive(Debug, Default)]
pub struct ScriptWatch {
    /// Panes the plugins were told about, with the last context seen (given again by `on_pane_close`).
    known: HashMap<u64, PaneContext>,
    /// Exit codes of panes whose program ended, until their `on_pane_close`.
    exit: HashMap<u64, i64>,
    /// Active tab and focused pane at the last check.
    focus: Option<(usize, u64)>,
    /// Output lines given in the current second.
    lines: (Option<Instant>, u32),
}

/// Minimum delay between two reads of the foreground command of a pane (for `on_ssh`).
const SSH_EVERY: Duration = Duration::from_millis(500);
/// Output lines given to the plugins per second and per window; the following ones are skipped, never queued.
pub const LINES_PER_SECOND: u32 = 200;
/// Finished lines read at most per wake-up of a pane.
const LINES_PER_WAKEUP: i64 = 64;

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

    /// Delivers `ev` (raised in pane `id`) to the plugins that handle it and may see this pane.
    pub(crate) fn script_fire(&mut self, id: u64, ev: Event) {
        if !self.scripts.as_ref().is_some_and(|r| r.handles(&ev)) {
            return;
        }
        let ctx = self.script_ctx(id);
        let mine = self.pane_scripts(id);
        self.script_deliver(Some(id), ev, ctx, mine);
    }

    fn script_deliver(&mut self, id: Option<u64>, ev: Event, ctx: PaneContext, mine: Vec<String>) {
        let attached = self.attached_scripts();
        let Some(rt) = self.scripts.as_mut() else { return };
        let accept = |name: &str| !attached.contains(name) || mine.iter().any(|m| m == name);
        let (fx, rep) = rt.fire_in(&ev, &ctx, &accept);
        self.script_apply(id.filter(|i| self.panes.contains_key(i)), fx, rep);
    }

    /// The pane as the plugins see it (`pane_id()`, `cwd()`, `title()`, `profile()`).
    fn script_ctx(&self, id: u64) -> PaneContext {
        let Some(p) = self.panes.get(&id) else { return PaneContext { pane_id: id as i64, ..PaneContext::default() } };
        PaneContext {
            pane_id: id as i64,
            cwd: p.session.cwd().map(|c| c.display().to_string()).unwrap_or_default(),
            title: self.display_title(id),
            profile: p.profile.clone(),
        }
    }

    /// Plugins attached to pane `id`: its profile's `scripts` and those of `msg script-attach`.
    pub(crate) fn pane_scripts(&self, id: u64) -> Vec<String> {
        let mut v = self.profile_ref(id).scripts.clone();
        if let Some(p) = self.panes.get(&id) {
            v.extend(p.script.attached.iter().cloned());
        }
        v
    }

    /// Every plugin attached to some pane or profile: those get the events of their panes only.
    fn attached_scripts(&self) -> HashSet<String> {
        let mut s: HashSet<String> = self.cfg.profiles.values().flat_map(|p| p.scripts.iter().cloned()).collect();
        for p in self.panes.values() {
            s.extend(p.script.attached.iter().cloned());
            if let Some(a) = &p.auto_profile {
                s.extend(a.scripts.iter().cloned());
            }
        }
        s
    }

    /// `termira msg script-attach`: attaches (or detaches) plugin `name` to pane `id`.
    pub(crate) fn script_attach(&mut self, id: u64, name: &str, detach: bool) -> Result<(), String> {
        let known = self.scripts.as_ref().is_some_and(|r| r.has(name));
        let Some(p) = self.panes.get_mut(&id) else { return Err(format!("no pane {id}")) };
        if detach {
            let before = p.script.attached.len();
            p.script.attached.retain(|n| n != name);
            return if before == p.script.attached.len() { Err(format!("plugin `{name}` is not attached to pane {id} by script-attach")) } else { Ok(()) };
        }
        if !known {
            return Err(format!("no plugin `{name}` is loaded (see `termira plugin list`)"));
        }
        if !p.script.attached.iter().any(|n| n == name) {
            p.script.attached.push(name.to_string());
        }
        Ok(())
    }

    /// Exit code of pane `id`, kept for its `on_pane_close`.
    pub(crate) fn script_exit_code(&mut self, id: u64, code: Option<i32>) {
        if self.scripts.is_some() {
            self.script_watch.exit.insert(id, code.map_or(-1, i64::from));
        }
    }

    /// Directory change (OSC 7) of pane `id`: `on_cwd`, once per new directory.
    pub(crate) fn script_cwd(&mut self, id: u64, path: &str) {
        let Some(p) = self.panes.get_mut(&id) else { return };
        if p.script.cwd.as_deref() == Some(path) {
            return;
        }
        let first = p.script.cwd.is_none();
        p.script.cwd = Some(path.to_string());
        if let Some(k) = self.script_watch.known.get_mut(&id) {
            k.cwd = path.to_string();
        }
        // The first report of a pane is where it starts, not a change.
        if !first {
            self.script_fire(id, Event::Cwd(path.to_string()));
        }
    }

    /// Foreground command of pane `id` read again (at most twice a second): `on_ssh` / `on_ssh_end` when it becomes or stops being `ssh`.
    pub(crate) fn script_ssh_check(&mut self, id: u64) {
        let wants = self.scripts.as_ref().is_some_and(|r| r.handles(&Event::SshEnd) || r.handles(&Event::Ssh { user: String::new(), host: String::new() }));
        if !wants {
            return;
        }
        let Some(p) = self.panes.get_mut(&id) else { return };
        let now = Instant::now();
        if p.script.ssh_checked.is_some_and(|t| now.duration_since(t) < SSH_EVERY) {
            p.script.ssh_pending = true;
            return;
        }
        p.script.ssh_pending = false;
        p.script.ssh_checked = Some(now);
        let cmd = p.session.foreground_cmdline().unwrap_or_default();
        let ctx = termira_config::auto_profile::Context::from_command_line(&cmd);
        let now_ssh = ctx.host.map(|h| (ctx.user.unwrap_or_default(), h));
        if now_ssh == p.script.ssh {
            return;
        }
        let before = std::mem::replace(&mut p.script.ssh, now_ssh.clone());
        if before.is_some() {
            self.script_fire(id, Event::SshEnd);
        }
        if let Some((user, host)) = now_ssh {
            self.script_fire(id, Event::Ssh { user, host });
        }
    }

    /// New finished lines of pane `id` for `on_output_line` (only when a plugin handles it). Lines beyond
    /// [`LINES_PER_SECOND`] for the window are skipped: the output is never slowed down by the plugins.
    pub(crate) fn script_output_lines(&mut self, id: u64) {
        if !self.scripts.as_ref().is_some_and(|r| r.handles(&Event::OutputLine(String::new()))) {
            return;
        }
        let now = Instant::now();
        if self.script_watch.lines.0.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1)) {
            self.script_watch.lines = (Some(now), 0);
        }
        let budget = LINES_PER_SECOND.saturating_sub(self.script_watch.lines.1) as usize;
        let Some(p) = self.panes.get_mut(&id) else { return };
        let skip = p.req.restore_text.is_some();
        let lines = {
            let t = p.session.term();
            let (lines, next) = finished_lines(&t, p.script.line_next, skip);
            p.script.line_next = Some(next);
            lines
        };
        let take = lines.len().min(budget);
        self.script_watch.lines.1 += take as u32;
        for l in lines.into_iter().take(take) {
            self.script_fire(id, Event::OutputLine(l));
        }
    }

    /// Periodic work of the script events: panes opened and closed, focus and tab changes, delayed `ssh` checks.
    pub(crate) fn script_tick(&mut self) -> Option<Instant> {
        let rt = self.scripts.as_ref()?;
        let probe = |e: Event| rt.handles(&e);
        let (open, close, focus, tab) = (probe(Event::PaneOpen(0)), probe(Event::PaneClose { id: 0, code: 0 }), probe(Event::Focus(0)), probe(Event::Tab(0)));
        // Panes: what appeared and what went away since the last turn (whatever the way: split, layout, tmux, drag...).
        let alive: Vec<u64> = self.panes.keys().copied().collect();
        let gone: Vec<u64> = self.script_watch.known.keys().filter(|id| !self.panes.contains_key(id)).copied().collect();
        for id in gone {
            let ctx = self.script_watch.known.remove(&id).unwrap_or_default();
            let code = self.script_watch.exit.remove(&id).unwrap_or(-1);
            if close {
                let mine = self.cfg.profile(Some(&ctx.profile)).scripts.clone();
                self.script_deliver(None, Event::PaneClose { id: id as i64, code }, ctx, mine);
            }
        }
        let mut fresh: Vec<u64> = alive.into_iter().filter(|id| !self.script_watch.known.contains_key(id)).collect();
        fresh.sort_unstable();
        for id in fresh {
            let ctx = self.script_ctx(id);
            self.script_watch.known.insert(id, ctx);
            if open {
                self.script_fire(id, Event::PaneOpen(id as i64));
            }
        }
        // Focus and tab.
        if let Some(f) = self.focused_id() {
            let now = (self.ws.active, f);
            let before = self.script_watch.focus.replace(now);
            if let Some((bt, bf)) = before {
                if tab && bt != now.0 {
                    self.script_fire(f, Event::Tab(now.0 as i64 + 1));
                }
                if focus && bf != now.1 {
                    self.script_fire(f, Event::Focus(f as i64));
                }
            }
        }
        // `ssh` checks skipped because they came too close together.
        let mut next: Option<Instant> = None;
        let pending: Vec<(u64, Option<Instant>)> = self.panes.iter().filter(|(_, p)| p.script.ssh_pending).map(|(id, p)| (*id, p.script.ssh_checked)).collect();
        let now = Instant::now();
        for (id, at) in pending {
            let due = at.map_or(now, |t| t + SSH_EVERY);
            if due <= now {
                self.script_ssh_check(id);
            } else {
                next = Some(next.map_or(due, |n: Instant| n.min(due)));
            }
        }
        next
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
    pub(crate) fn script_apply(&mut self, pane: Option<u64>, effects: Vec<Effect>, reports: Vec<Report>) {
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
                // Same cleaning as the engine, again: a title or status text is never more than plain text.
                Effect::Title(t) => {
                    let t = termira_config::template::clean(&t);
                    if let Some(p) = target.and_then(|id| self.panes.get_mut(&id)) {
                        p.custom_title = Some(t).filter(|t| !t.is_empty());
                    }
                    self.request_redraw();
                }
                Effect::TabTitle(t) => {
                    let t = termira_config::template::clean(&t);
                    if let Some(tab) = target.and_then(|id| self.ws.tabs.iter_mut().find(|tab| tab.contains(id))) {
                        tab.title = Some(t).filter(|t| !t.is_empty());
                    }
                    self.request_redraw();
                }
                Effect::Status(l, r) => self.set_status(Some(&l), Some(&r)),
                Effect::SendText(t) => {
                    if !t.chars().any(termira_plugin::is_hostile)
                        && let Some(p) = target.and_then(|id| self.panes.get(&id)) {
                            p.session.write_str(&t);
                        }
                }
                Effect::Split(dir) => {
                    let o = match dir.as_str() {
                        "right" => termira_layout::Orientation::Vertical,
                        "down" => termira_layout::Orientation::Horizontal,
                        _ => continue,
                    };
                    self.split(o, super::SpawnReq::default(), target.filter(|t| self.panes.contains_key(t)));
                }
                Effect::NewTab => {
                    let profile = target.and_then(|t| self.panes.get(&t)).map(|p| p.profile.clone());
                    self.new_tab(super::SpawnReq { profile, ..super::SpawnReq::default() });
                }
                Effect::SetProfile(name) => {
                    if !self.cfg.profiles.contains_key(&name) {
                        eprintln!("termira: plugin: set_profile: no profile `{name}`");
                        continue;
                    }
                    if let Some(p) = target.and_then(|id| self.panes.get_mut(&id))
                        && p.profile != name
                    {
                        p.profile = name;
                        // The [[auto_profile]] rules apply again on top of the new profile.
                        p.auto_seen = None;
                        p.auto_profile = None;
                        if let Some(id) = target {
                            self.auto_profile_check(id);
                        }
                        self.refresh_theme();
                        self.apply_font();
                        self.request_redraw();
                    }
                }
                Effect::OpenLayout(name) => {
                    if let Err(e) = self.open_layout(&name) {
                        eprintln!("termira: plugin: open_layout: {e}");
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

/// Finished lines (before the cursor line, not continued on it) from absolute line `next` on, and the next line to read.
/// The alternate screen gives nothing; `skip_existing`: on the first read, start at the cursor (restored session).
/// At most [`LINES_PER_WAKEUP`] lines: older ones are dropped, like the triggers do.
fn finished_lines<T>(term: &termira_term::term::Term<T>, next: Option<i64>, skip_existing: bool) -> (Vec<String>, i64) {
    let base = term.grid().scrolled_total as i64;
    let cur_abs = base + term.grid().cursor.point.line.0 as i64;
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return (vec![], cur_abs);
    }
    let top_abs = base + term.topmost_line().0 as i64;
    let start = next.unwrap_or(if skip_existing { cur_abs } else { top_abs }).max(top_abs).max(cur_abs - LINES_PER_WAKEUP).min(cur_abs);
    if start >= cur_abs {
        return (vec![], cur_abs);
    }
    let mut lines = termira_term::search::logical_lines(term, Line((start - base) as i32), Line((cur_abs - 1 - base) as i32));
    let last_row = Line((cur_abs - 1 - base) as i32);
    let cols = term.columns();
    let mut done_to = cur_abs;
    if cols > 0 && term.grid()[last_row][Column(cols - 1)].flags.contains(Flags::WRAPLINE) && let Some(l) = lines.pop() {
        done_to = l.points.first().map_or(cur_abs, |p| base + p.line.0 as i64);
    }
    let out = lines.iter().map(|l| l.chars.iter().collect::<String>().trim_end().to_string()).collect();
    (out, done_to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_term::event::VoidListener;
    use termira_term::term::{Config, Term};
    use termira_term::vte::ansi::{Processor, StdSyncHandler};

    struct Size(usize, usize);
    impl Dimensions for Size {
        fn total_lines(&self) -> usize {
            self.1
        }
        fn screen_lines(&self) -> usize {
            self.1
        }
        fn columns(&self) -> usize {
            self.0
        }
    }

    fn term(text: &str) -> Term<VoidListener> {
        let mut t = Term::new(Config::default(), &Size(20, 5), VoidListener);
        let mut p: Processor<StdSyncHandler> = Processor::new();
        p.advance(&mut t, text.as_bytes());
        t
    }

    #[test]
    fn finished_lines_skip_the_cursor_line_and_follow_scrolling() {
        let t = term("one\r\ntwo\r\nthr");
        let (l, next) = finished_lines(&t, None, false);
        assert_eq!(l, vec!["one", "two"]);
        let (l, next2) = finished_lines(&t, Some(next), false);
        assert!(l.is_empty() && next2 == next, "nothing new");
        let t = term("a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng");
        let (l, _) = finished_lines(&t, None, false);
        assert_eq!(l, vec!["a", "b", "c", "d", "e", "f"], "lines in the scrollback count too");
        let (l, _) = finished_lines(&t, None, true);
        assert!(l.is_empty(), "a restored pane starts at the cursor");
    }

    #[test]
    fn a_line_wrapping_onto_the_cursor_line_is_not_finished() {
        let t = term("done\r\n0123456789012345678901234");
        let (l, next) = finished_lines(&t, None, false);
        assert_eq!(l, vec!["done"]);
        let t2 = term("done\r\n0123456789012345678901234\r\nx");
        let (l, _) = finished_lines(&t2, Some(next), false);
        assert_eq!(l, vec!["0123456789012345678901234"]);
    }

    #[test]
    fn the_alternate_screen_gives_nothing() {
        let t = term("\x1b[?1049hfull\r\nscreen\r\n");
        assert!(finished_lines(&t, None, false).0.is_empty());
    }
}
