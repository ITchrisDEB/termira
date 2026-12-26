//! Loading, hot reload and dispatch of the plugins.

use std::collections::HashMap;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rhai::{AST, CallFnOptions, Dynamic, Engine, Scope};

use crate::engine::{self, Shared, describe, to_dynamic};
use crate::{Effect, MAX_FILE, MAX_LINE, MAX_SPAWN_PER_MINUTE, MAX_TEXT};

/// Resource limits of one handler call (and of the script's top level when it is loaded).
#[derive(Debug, Clone)]
pub struct Limits {
    pub max_operations: u64,
    pub max_call_levels: usize,
    pub max_expr_depth: usize,
    pub max_string_size: usize,
    pub max_collection_size: usize,
    pub timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_operations: 200_000,
            max_call_levels: 32,
            max_expr_depth: 64,
            max_string_size: 64 * 1024,
            max_collection_size: 4096,
            timeout: Duration::from_millis(250),
        }
    }
}

/// An event a plugin can handle: it calls the script function of the same name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// `on_start()`: at start-up and after a (re)load of the plugin.
    Start,
    /// `on_command_end(command, ok, seconds)`.
    CommandEnd { command: String, ok: bool, seconds: i64 },
    /// `on_title(title)`.
    Title(String),
    /// `on_bell()`.
    Bell,
    /// `on_output_line(line)`: a finished line of output.
    OutputLine(String),
    /// `on_pane_open(id)`: a pane was created.
    PaneOpen(i64),
    /// `on_pane_close(id, exit_code)`: a pane was closed (`exit_code` -1 when unknown).
    PaneClose { id: i64, code: i64 },
    /// `on_focus(id)`: another pane got the focus.
    Focus(i64),
    /// `on_tab(index)`: another tab became active (1 for the first).
    Tab(i64),
    /// `on_cwd(path)`: the directory of the pane changed (OSC 7).
    Cwd(String),
    /// `on_ssh(user, host)`: the foreground program became `ssh` (`user` empty when not given).
    Ssh { user: String, host: String },
    /// `on_ssh_end()`: the foreground program is no longer `ssh`.
    SshEnd,
}

/// All handler names a plugin may define, with their arity, in the order of the documentation.
pub const HANDLERS: &[(&str, usize)] = &[
    ("on_start", 0),
    ("on_command_end", 3),
    ("on_title", 1),
    ("on_bell", 0),
    ("on_output_line", 1),
    ("on_pane_open", 1),
    ("on_pane_close", 2),
    ("on_focus", 1),
    ("on_tab", 1),
    ("on_cwd", 1),
    ("on_ssh", 2),
    ("on_ssh_end", 0),
];

impl Event {
    /// Name of the script function and number of parameters.
    pub fn handler(&self) -> (&'static str, usize) {
        let name = match self {
            Event::Start => "on_start",
            Event::CommandEnd { .. } => "on_command_end",
            Event::Title(_) => "on_title",
            Event::Bell => "on_bell",
            Event::OutputLine(_) => "on_output_line",
            Event::PaneOpen(_) => "on_pane_open",
            Event::PaneClose { .. } => "on_pane_close",
            Event::Focus(_) => "on_focus",
            Event::Tab(_) => "on_tab",
            Event::Cwd(_) => "on_cwd",
            Event::Ssh { .. } => "on_ssh",
            Event::SshEnd => "on_ssh_end",
        };
        let arity = HANDLERS.iter().find(|(n, _)| *n == name).map_or(0, |(_, a)| *a);
        (name, arity)
    }

    fn args(&self) -> Vec<Dynamic> {
        let cut = |s: &str| -> String { s.chars().take(MAX_TEXT * 4).collect() };
        match self {
            Event::Start | Event::Bell | Event::SshEnd => vec![],
            Event::CommandEnd { command, ok, seconds } => vec![to_dynamic(cut(command)), to_dynamic(*ok), to_dynamic(*seconds)],
            Event::Title(t) | Event::Cwd(t) => vec![to_dynamic(cut(t))],
            Event::OutputLine(t) => vec![to_dynamic(cut_bytes(t, MAX_LINE).to_string())],
            Event::PaneOpen(n) | Event::Focus(n) | Event::Tab(n) => vec![to_dynamic(*n)],
            Event::PaneClose { id, code } => vec![to_dynamic(*id), to_dynamic(*code)],
            Event::Ssh { user, host } => vec![to_dynamic(cut(user)), to_dynamic(cut(host))],
        }
    }

    /// Builds an event from a handler name and its arguments as text (`termira plugin run FILE on_title vim`).
    pub fn parse(name: &str, args: &[String]) -> Result<Event, String> {
        let Some((_, arity)) = HANDLERS.iter().find(|(n, _)| *n == name) else {
            let all: Vec<&str> = HANDLERS.iter().map(|(n, _)| *n).collect();
            return Err(format!("unknown event `{name}` (one of: {})", all.join(", ")));
        };
        if args.len() != *arity {
            return Err(format!("{name} takes {arity} argument(s), {} given", args.len()));
        }
        let int = |i: usize| args[i].trim().parse::<i64>().map_err(|_| format!("{name}: argument {} must be a number", i + 1));
        let s = |i: usize| args[i].clone();
        Ok(match name {
            "on_start" => Event::Start,
            "on_command_end" => {
                let ok = match args[1].as_str() {
                    "true" | "ok" | "0" => true,
                    "false" | "fail" | "1" => false,
                    _ => return Err(format!("{name}: argument 2 must be true or false")),
                };
                Event::CommandEnd { command: s(0), ok, seconds: int(2)? }
            }
            "on_title" => Event::Title(s(0)),
            "on_bell" => Event::Bell,
            "on_output_line" => Event::OutputLine(s(0)),
            "on_pane_open" => Event::PaneOpen(int(0)?),
            "on_pane_close" => Event::PaneClose { id: int(0)?, code: int(1)? },
            "on_focus" => Event::Focus(int(0)?),
            "on_tab" => Event::Tab(int(0)?),
            "on_cwd" => Event::Cwd(s(0)),
            "on_ssh" => Event::Ssh { user: s(0), host: s(1) },
            _ => Event::SshEnd,
        })
    }
}

/// `s` cut to at most `max` bytes, on a character boundary.
pub(crate) fn cut_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The pane an event comes from, as the read-only host functions `pane_id()`, `cwd()`, `title()` and `profile()` show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaneContext {
    /// -1 when the event belongs to no pane.
    pub pane_id: i64,
    pub cwd: String,
    pub title: String,
    pub profile: String,
}

/// An error of a plugin (load or call), reported to the user and never fatal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub plugin: String,
    pub message: String,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "plugin {}: {}", self.plugin, self.message)
    }
}

/// What `termira plugin list` shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    pub name: String,
    pub path: PathBuf,
    pub handlers: Vec<String>,
}

/// Consecutive failures (error, timeout, panic) after which a plugin is disabled until its file changes.
pub const MAX_FAILURES: u32 = 3;
/// A report identical to a recent one (same plugin and message) is dropped for this long.
const REPORT_QUIET: Duration = Duration::from_secs(30);

struct Plugin {
    name: String,
    path: PathBuf,
    stamp: (SystemTime, u64),
    ast: AST,
    scope: Scope<'static>,
    handlers: Vec<&'static str>,
    failures: u32,
    disabled: bool,
    /// Times of the last pane-creating effects, for the per-minute cap.
    spawns: Vec<Instant>,
}

/// The set of loaded plugins and the engine that runs them.
pub struct Runtime {
    engine: Engine,
    shared: Shared,
    limits: Limits,
    dir: Option<PathBuf>,
    plugins: Vec<Plugin>,
    /// Files that failed to load, by path, with the stamp they had (not retried until they change).
    broken: HashMap<PathBuf, (SystemTime, u64)>,
    last_scan: Option<Instant>,
    /// Effects of `on_start` calls made while scanning, handed out by the next `load_dir` / `fire`.
    pending: Vec<Effect>,
    /// Recent reports, to drop repeats.
    seen: HashMap<(String, String), Instant>,
    dir_warned: bool,
}

/// Minimum delay between two directory scans for hot reload.
const SCAN_EVERY: Duration = Duration::from_secs(2);

fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl Runtime {
    pub fn new(limits: Limits) -> Runtime {
        let shared = Shared::default();
        let engine = engine::build(&limits, &shared);
        Runtime { engine, shared, limits, dir: None, plugins: vec![], broken: HashMap::new(), last_scan: None, pending: vec![], seen: HashMap::new(), dir_warned: false }
    }

    /// Compiles `source` without running it: the handlers it defines, or the first error. Used by `termira plugin check`.
    pub fn check_source(&self, source: &str) -> Result<Vec<&'static str>, String> {
        let ast = guard(|| self.engine.compile(source).map_err(|e| e.to_string()))??;
        Ok(handlers_of(&ast))
    }

    /// Checks a file: size, syntax, handlers; also runs its top level once under the limits.
    pub fn check_file(&mut self, path: &Path) -> Result<Vec<&'static str>, String> {
        let (plugin, _) = self.compile_file(path).map_err(|e| e.message)?;
        Ok(plugin.handlers)
    }

    /// Loads (or reloads) every `.rhai` file of `dir`; later calls to [`Runtime::fire`] rescan it on change. Returns the effects of the `on_start` handlers and the load errors.
    pub fn load_dir(&mut self, dir: &Path) -> (Vec<Effect>, Vec<Report>) {
        self.dir = Some(dir.to_path_buf());
        let reports = self.scan(true);
        (std::mem::take(&mut self.pending), reports)
    }

    /// The plugins currently loaded.
    pub fn list(&self) -> Vec<PluginInfo> {
        self.plugins.iter().map(|p| PluginInfo { name: p.name.clone(), path: p.path.clone(), handlers: p.handlers.iter().map(|h| h.to_string()).collect() }).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// True when at least one loaded plugin handles `ev`: lets the caller skip building the event.
    pub fn handles(&self, ev: &Event) -> bool {
        let (name, _) = ev.handler();
        self.plugins.iter().any(|p| p.handlers.contains(&name))
    }

    /// Delivers `ev` to every plugin that handles it, with no pane context. See [`Runtime::fire_in`].
    pub fn fire(&mut self, ev: &Event) -> (Vec<Effect>, Vec<Report>) {
        self.fire_in(ev, &PaneContext { pane_id: -1, ..PaneContext::default() }, &|_| true)
    }

    /// Delivers `ev`, raised in the pane described by `ctx`, to every plugin that handles it and that `accept` takes (by name:
    /// the application keeps a plugin attached to some panes away from the others). Returns the effects to apply and the
    /// errors (a failing plugin does not stop the others). Rescans the directory first when the last scan is old enough (hot reload).
    pub fn fire_in(&mut self, ev: &Event, ctx: &PaneContext, accept: &dyn Fn(&str) -> bool) -> (Vec<Effect>, Vec<Report>) {
        let mut reports = Vec::new();
        let scanned = self.scan(false);
        let mut effects = std::mem::take(&mut self.pending);
        let (name, _) = ev.handler();
        *self.shared.ctx.borrow_mut() = ctx.clone();
        let now = Instant::now();
        for p in &mut self.plugins {
            if p.disabled || !p.handlers.contains(&name) || !accept(&p.name) {
                continue;
            }
            self.shared.effects.borrow_mut().clear();
            self.shared.deadline.set(Some(Instant::now() + self.limits.timeout));
            let engine = &self.engine;
            let r = guard(|| engine.call_fn_with_options::<Dynamic>(CallFnOptions::new().eval_ast(false).rewind_scope(true), &mut p.scope, &p.ast, name, ev.args()).map_err(|e| describe(&e)));
            self.shared.deadline.set(None);
            // Effects recorded before an error are kept: they were valid host calls.
            let mut capped = false;
            p.spawns.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            for e in self.shared.effects.borrow_mut().drain(..) {
                if e.creates_panes() {
                    if p.spawns.len() >= MAX_SPAWN_PER_MINUTE {
                        capped = true;
                        continue;
                    }
                    p.spawns.push(now);
                }
                effects.push(tag(&p.name, e));
            }
            if capped {
                reports.push(Report { plugin: p.name.clone(), message: format!("{name}: more than {MAX_SPAWN_PER_MINUTE} split/new_tab/open_layout in a minute, the next ones are dropped") });
            }
            match r.and_then(|r| r) {
                Ok(_) => p.failures = 0,
                Err(m) => {
                    p.failures += 1;
                    reports.push(Report { plugin: p.name.clone(), message: format!("{name}: {m}") });
                    if p.failures >= MAX_FAILURES {
                        p.disabled = true;
                        reports.push(Report { plugin: p.name.clone(), message: format!("disabled after {MAX_FAILURES} consecutive failures; edit the file to enable it again") });
                    }
                }
            }
        }
        *self.shared.ctx.borrow_mut() = PaneContext::default();
        let mut all = scanned;
        all.extend(self.dedupe(reports));
        (effects, all)
    }

    /// Whether a plugin of this name is loaded.
    pub fn has(&self, name: &str) -> bool {
        self.plugins.iter().any(|p| p.name == name)
    }

    /// `termira plugin run`: loads one file, runs its top level then the handler of `ev` with `ctx`, and returns every effect asked
    /// for (top level first), without applying anything. Error when the file is invalid, does not handle `ev` or fails.
    pub fn run_once(&mut self, path: &Path, ev: &Event, ctx: &PaneContext) -> Result<Vec<Effect>, String> {
        let (mut p, mut effects) = self.compile_file(path).map_err(|e| e.message)?;
        let (name, _) = ev.handler();
        if !p.handlers.contains(&name) {
            let h = if p.handlers.is_empty() { "none".to_string() } else { p.handlers.join(", ") };
            return Err(format!("the plugin does not define {name} with {} parameter(s) (it handles: {h})", ev.handler().1));
        }
        *self.shared.ctx.borrow_mut() = ctx.clone();
        self.shared.effects.borrow_mut().clear();
        self.shared.deadline.set(Some(Instant::now() + self.limits.timeout));
        let engine = &self.engine;
        let r = guard(|| engine.call_fn_with_options::<Dynamic>(CallFnOptions::new().eval_ast(false).rewind_scope(true), &mut p.scope, &p.ast, name, ev.args()).map_err(|e| describe(&e)));
        self.shared.deadline.set(None);
        *self.shared.ctx.borrow_mut() = PaneContext::default();
        effects.extend(self.shared.effects.borrow_mut().drain(..).map(|e| tag(&p.name, e)));
        r.and_then(|r| r).map(|_| ()).map_err(|m| format!("{name}: {m}"))?;
        Ok(effects)
    }

    /// Drops the reports already given in the last 30 seconds (same plugin and message).
    fn dedupe(&mut self, reports: Vec<Report>) -> Vec<Report> {
        let now = Instant::now();
        self.seen.retain(|_, t| now.duration_since(*t) < REPORT_QUIET);
        reports.into_iter().filter(|r| self.seen.insert((r.plugin.clone(), r.message.clone()), now).is_none()).collect()
    }

    fn compile_file(&mut self, path: &Path) -> Result<(Plugin, Vec<Effect>), Report> {
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("plugin").to_string();
        let fail = |m: String| Report { plugin: name.clone(), message: m };
        let meta = std::fs::symlink_metadata(path).map_err(|e| fail(e.to_string()))?;
        if !meta.is_file() {
            return Err(fail("not a regular file (symbolic links are refused)".into()));
        }
        let st = stamp(path).ok_or_else(|| fail("cannot read the file".into()))?;
        let mut src = String::new();
        let n = std::fs::File::open(path).and_then(|f| f.take(MAX_FILE + 1).read_to_string(&mut src)).map_err(|e| fail(e.to_string()))?;
        if n as u64 > MAX_FILE {
            return Err(fail(format!("file larger than {} KiB", MAX_FILE / 1024)));
        }
        let engine = &self.engine;
        let ast = guard(|| engine.compile(&src).map_err(|e| e.to_string())).and_then(|r| r).map_err(fail)?;
        // The top level runs once, under the same limits, to define constants and call host functions.
        let mut scope = Scope::new();
        self.shared.effects.borrow_mut().clear();
        self.shared.deadline.set(Some(Instant::now() + self.limits.timeout));
        let r = guard(|| engine.run_ast_with_scope(&mut scope, &ast).map_err(|e| describe(&e)));
        self.shared.deadline.set(None);
        let fx: Vec<Effect> = self.shared.effects.borrow_mut().drain(..).map(|e| tag(&name, e)).collect();
        r.and_then(|r| r).map_err(fail)?;
        let handlers = handlers_of(&ast);
        Ok((Plugin { name, path: path.to_path_buf(), stamp: st, ast, scope, handlers, failures: 0, disabled: false, spawns: vec![] }, fx))
    }

    /// Rescans the directory: loads new or changed files, forgets removed ones.
    fn scan(&mut self, force: bool) -> Vec<Report> {
        let mut reports = Vec::new();
        let Some(dir) = self.dir.clone() else { return reports };
        if !force && self.last_scan.is_some_and(|t| t.elapsed() < SCAN_EVERY) {
            return reports;
        }
        self.last_scan = Some(Instant::now());
        let mut files: Vec<PathBuf> = match std::fs::read_dir(&dir) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                // `symlink_metadata`: a symbolic link is never followed (it would let another file be loaded as a plugin).
                .filter(|p| p.extension().is_some_and(|x| x == "rhai") && std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()))
                .collect(),
            Err(_) => vec![],
        };
        files.sort();
        if !self.dir_warned && dir_writable_by_others(&dir) {
            self.dir_warned = true;
            reports.push(Report { plugin: "(directory)".into(), message: format!("{} is writable by group or others: anyone who can write there runs code in your terminal (chmod go-w)", dir.display()) });
        }
        self.plugins.retain(|p| files.contains(&p.path));
        self.broken.retain(|p, _| files.contains(p));
        let mut loaded = Vec::new();
        for f in files {
            let Some(st) = stamp(&f) else { continue };
            if self.plugins.iter().any(|p| p.path == f && p.stamp == st) || self.broken.get(&f) == Some(&st) {
                continue;
            }
            self.plugins.retain(|p| p.path != f);
            match self.compile_file(&f) {
                Ok((p, _fx)) => {
                    self.broken.remove(&f);
                    loaded.push(p.name.clone());
                    self.plugins.push(p);
                }
                Err(r) => {
                    self.broken.insert(f.clone(), st);
                    reports.push(r);
                }
            }
        }
        self.plugins.sort_by(|a, b| a.path.cmp(&b.path));
        // A freshly (re)loaded plugin gets its `on_start`.
        for name in loaded {
            if let Some(i) = self.plugins.iter().position(|p| p.name == name && p.handlers.contains(&"on_start")) {
                self.shared.effects.borrow_mut().clear();
                self.shared.deadline.set(Some(Instant::now() + self.limits.timeout));
                let p = &mut self.plugins[i];
                let engine = &self.engine;
                let r = guard(|| engine.call_fn_with_options::<Dynamic>(CallFnOptions::new().eval_ast(false).rewind_scope(true), &mut p.scope, &p.ast, "on_start", ()).map_err(|e| describe(&e)));
                self.shared.deadline.set(None);
                let fx: Vec<Effect> = self.shared.effects.borrow_mut().drain(..).map(|e| tag(&p.name, e)).collect();
                self.pending.extend(fx);
                if let Err(m) = r.and_then(|r| r) {
                    p.disabled = true;
                    reports.push(Report { plugin: p.name.clone(), message: format!("on_start: {m} (plugin disabled until its file changes)") });
                }
            }
        }
        self.dedupe(reports)
    }
}

fn handlers_of(ast: &AST) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = HANDLERS.iter().filter(|(n, a)| ast.iter_functions().any(|f| f.name == *n && f.params.len() == *a)).map(|(n, _)| *n).collect();
    v.dedup();
    v
}

/// Log lines get the plugin name; other effects pass through unchanged.
fn tag(plugin: &str, e: Effect) -> Effect {
    match e {
        Effect::Log(m) => Effect::Log(format!("[{plugin}] {m}")),
        other => other,
    }
}

/// Runs a Rhai call and turns a panic (a bug in the engine or a host function) into an error message instead of unwinding into the application.
pub(crate) fn guard<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| "internal error (the script engine panicked)".to_string())
}

#[cfg(unix)]
fn dir_writable_by_others(dir: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(dir).is_ok_and(|m| m.permissions().mode() & 0o022 != 0)
}
