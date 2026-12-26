//! The sandboxed Rhai engine and its host functions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use rhai::{Dynamic, Engine, EvalAltResult};

use crate::{Effect, Limits, MAX_EFFECTS, MAX_SEND, MAX_SPAWN_PER_CALL, MAX_TEXT, PaneContext};

/// Effects recorded during one call, the deadline of that call and the pane it runs for (read by `pane_id()`, `cwd()`...).
#[derive(Clone, Default)]
pub(crate) struct Shared {
    pub effects: Rc<RefCell<Vec<Effect>>>,
    pub deadline: Rc<Cell<Option<Instant>>>,
    pub ctx: Rc<RefCell<PaneContext>>,
}

type Res = Result<(), Box<EvalAltResult>>;

/// Characters a plugin can never put into a message, badge, log line or typed text (shared rule, see `termira_unicode::is_hostile`).
pub use termira_unicode::is_hostile;

fn clip(s: &str) -> String {
    s.chars().filter(|c| !is_hostile(*c)).take(MAX_TEXT).collect()
}

/// The only actions a plugin may trigger: navigation, view and read-only helpers. Nothing that quits, closes, pastes, types, reloads or
/// edits the configuration, resets or respawns a pane, broadcasts, changes read-only/passthrough, or talks to tmux or agents.
pub const ALLOWED_ACTIONS: &[&str] = &[
    "new-tab", "next-tab", "prev-tab", "last-tab", "focus-next", "focus-prev", "focus-up", "focus-down", "focus-left", "focus-right",
    "zoom-pane", "equalize-panes", "font-bigger", "font-smaller", "font-reset", "scroll-page-up", "scroll-page-down", "scroll-line-up",
    "scroll-line-down", "scroll-top", "scroll-bottom", "prev-prompt", "next-prompt", "block-prev", "block-next", "search", "command-palette",
    "toggle-tab-bar", "toggle-status-bar", "toggle-fullscreen", "copy-last-output",
];

/// Whether a plugin may run action `name` (exact match on [`ALLOWED_ACTIONS`]).
pub fn action_allowed(name: &str) -> bool {
    ALLOWED_ACTIONS.contains(&name)
}

fn record(sh: &Shared, e: Effect) -> Res {
    let mut v = sh.effects.borrow_mut();
    if v.len() >= MAX_EFFECTS {
        return Err(format!("too many host calls in one handler (limit {MAX_EFFECTS})").into());
    }
    if e.creates_panes() && v.iter().filter(|x| x.creates_panes()).count() >= MAX_SPAWN_PER_CALL {
        return Err(format!("too many split/new_tab/open_layout calls in one handler (limit {MAX_SPAWN_PER_CALL})").into());
    }
    v.push(e);
    Ok(())
}

/// Directions accepted by `split(direction)`.
pub const SPLIT_DIRECTIONS: &[&str] = &["right", "down"];

/// Whether `name` can be the name of a profile or a layout given by a script: 1 to 64 characters, no control, invisible or
/// direction-changing character. The application then accepts only a name that exists in the configuration.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(is_hostile)
}

/// Whether `name` looks like an action name (`new-tab`, `focus-up`...): lower-case letters, digits and `-` only.
/// Command forms (`run:`, `spawn:`, `send:`) contain a colon and are therefore impossible from a plugin.
pub fn valid_action_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Builds an engine with the limits and the host API; nothing else is reachable from a script.
pub(crate) fn build(limits: &Limits, sh: &Shared) -> Engine {
    let mut e = Engine::new();
    e.set_max_operations(limits.max_operations);
    e.set_max_call_levels(limits.max_call_levels);
    e.set_max_expr_depths(limits.max_expr_depth, limits.max_expr_depth / 2);
    e.set_max_string_size(limits.max_string_size);
    e.set_max_array_size(limits.max_collection_size);
    e.set_max_map_size(limits.max_collection_size);
    e.set_max_variables(256);
    e.set_max_functions(128);
    e.disable_symbol("eval");
    // `print` and `debug` would write to the real stdout/stderr of the terminal: they go to the log instead.
    let s = sh.clone();
    e.on_print(move |t| {
        let _ = record(&s, Effect::Log(clip(t)));
    });
    let s = sh.clone();
    e.on_debug(move |t, _, _| {
        let _ = record(&s, Effect::Log(clip(t)));
    });
    // Wall-clock timeout, checked every 256 operations to keep the cost low.
    let d = sh.deadline.clone();
    e.on_progress(move |ops| {
        if ops % 256 == 0 && d.get().is_some_and(|t| Instant::now() >= t) {
            return Some("wall-clock timeout".into());
        }
        None
    });

    let s = sh.clone();
    e.register_fn("notify", move |m: &str| -> Res { record(&s, Effect::Notify(clip(m))) });
    let s = sh.clone();
    e.register_fn("log", move |m: &str| -> Res { record(&s, Effect::Log(clip(m))) });
    let s = sh.clone();
    e.register_fn("set_badge", move |m: &str| -> Res { record(&s, Effect::Badge(clip(m))) });
    let s = sh.clone();
    e.register_fn("set_title", move |m: &str| -> Res { record(&s, Effect::Title(clip(m))) });
    let s = sh.clone();
    e.register_fn("set_tab_title", move |m: &str| -> Res { record(&s, Effect::TabTitle(clip(m))) });
    let s = sh.clone();
    e.register_fn("set_status", move |l: &str, r: &str| -> Res { record(&s, Effect::Status(clip(l), clip(r))) });
    let s = sh.clone();
    e.register_fn("run_action", move |name: &str| -> Res {
        if !valid_action_name(name) || !action_allowed(name) {
            return Err(format!("run_action: `{}` is not an action plugins may run", clip(name)).into());
        }
        record(&s, Effect::Action(name.to_string()))
    });
    let s = sh.clone();
    e.register_fn("send_text", move |t: &str| -> Res {
        if t.len() > MAX_SEND {
            return Err(format!("send_text: text longer than {MAX_SEND} bytes").into());
        }
        if t.chars().any(is_hostile) {
            return Err("send_text: control, invisible or direction-changing characters (Enter, Escape, bidi, zero-width...) are refused".into());
        }
        record(&s, Effect::SendText(t.to_string()))
    });
    let s = sh.clone();
    e.register_fn("split", move |dir: &str| -> Res {
        if !SPLIT_DIRECTIONS.contains(&dir) {
            return Err(format!("split: direction `{}` is not right or down", clip(dir)).into());
        }
        record(&s, Effect::Split(dir.to_string()))
    });
    let s = sh.clone();
    e.register_fn("new_tab", move || -> Res { record(&s, Effect::NewTab) });
    let s = sh.clone();
    e.register_fn("set_profile", move |name: &str| -> Res {
        if !valid_name(name) {
            return Err("set_profile: invalid profile name".into());
        }
        record(&s, Effect::SetProfile(name.to_string()))
    });
    let s = sh.clone();
    e.register_fn("open_layout", move |name: &str| -> Res {
        if !valid_name(name) {
            return Err("open_layout: invalid layout name".into());
        }
        record(&s, Effect::OpenLayout(name.to_string()))
    });
    // Read-only facts about the pane the event comes from (set by the runtime before each call).
    let s = sh.clone();
    e.register_fn("pane_id", move || -> i64 { s.ctx.borrow().pane_id });
    let s = sh.clone();
    e.register_fn("cwd", move || -> String { s.ctx.borrow().cwd.clone() });
    let s = sh.clone();
    e.register_fn("title", move || -> String { s.ctx.borrow().title.clone() });
    let s = sh.clone();
    e.register_fn("profile", move || -> String { s.ctx.borrow().profile.clone() });
    e
}

/// Converts a Rhai error into one readable line.
pub(crate) fn describe(err: &EvalAltResult) -> String {
    match err {
        EvalAltResult::ErrorTerminated(..) => "terminated: wall-clock timeout".into(),
        EvalAltResult::ErrorTooManyOperations(..) => "terminated: too many operations".into(),
        other => other.to_string().lines().next().unwrap_or("error").chars().take(300).collect(),
    }
}

pub(crate) fn to_dynamic<T: Into<Dynamic>>(v: T) -> Dynamic {
    v.into()
}
