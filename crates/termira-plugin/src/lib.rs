//! In-process plugin runtime for termira: sandboxed [Rhai](https://github.com/rhaiscript/rhai) scripts (MIT OR Apache-2.0).
//!
//! The runtime never touches the application. A plugin handler runs under strict limits (operations, call depth, string/array/map size,
//! wall-clock timeout) and can only call the host functions registered here; each of them just *records* an [`Effect`]. The caller
//! (the application) validates and applies the effects afterwards, so a plugin has no more power than the effects below.
//! There is no file, network, process, module or `eval` access in the engine at all. Errors are reported, never fatal.

mod engine;
mod runtime;

#[cfg(test)]
pub(crate) use runtime::guard as runtime_guard_for_test;

mod api;

pub use api::{ApiItem, EVENTS, FUNCTIONS, api_markdown};
pub use engine::{ALLOWED_ACTIONS, SPLIT_DIRECTIONS, action_allowed, is_hostile, valid_name};
pub use runtime::{Event, HANDLERS, Limits, PaneContext, PluginInfo, Report, Runtime};

/// What a plugin asked the host to do. Produced by the host functions, applied (and validated again) by the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// `notify(msg)`: a notification (toast) in the window.
    Notify(String),
    /// `run_action(name)`: a built-in action by name (never a command line).
    Action(String),
    /// `set_badge(text)`: the badge of the focused pane.
    Badge(String),
    /// `send_text(text)`: printable text typed into the focused pane (no control character, so it can never press Enter).
    SendText(String),
    /// `log(msg)`: a line for the diagnostic log.
    Log(String),
    /// `set_title(text)`: the title of the pane (empty = automatic again).
    Title(String),
    /// `set_tab_title(text)`: the title of the pane's tab (empty = automatic again).
    TabTitle(String),
    /// `set_status(left, right)`: the text of the status bar, per side (empty = that side's template again).
    Status(String, String),
    /// `split(direction)`: splits the pane (`right` or `down`) and starts the profile's shell in the new pane.
    Split(String),
    /// `new_tab()`: a new tab with the profile's shell.
    NewTab,
    /// `set_profile(name)`: the pane takes another profile of the configuration.
    SetProfile(String),
    /// `open_layout(name)`: opens a layout of the configuration (`[layouts.NAME]`).
    OpenLayout(String),
}

impl Effect {
    /// Whether the effect creates panes (`split`, `new_tab`, `open_layout`): those are capped per call and per minute.
    pub fn creates_panes(&self) -> bool {
        matches!(self, Effect::Split(_) | Effect::NewTab | Effect::OpenLayout(_))
    }
}

/// Maximum length of a notification, badge, title, status text or log line (characters).
pub const MAX_TEXT: usize = 512;
/// Maximum length of the text of one `send_text` call (bytes), like a prompt line.
pub const MAX_SEND: usize = 4096;
/// Maximum number of effects one handler call may produce; the following ones are dropped.
pub const MAX_EFFECTS: usize = 32;
/// Maximum number of pane-creating effects (`split`, `new_tab`, `open_layout`) of one handler call.
pub const MAX_SPAWN_PER_CALL: usize = 4;
/// Maximum number of pane-creating effects of one plugin in a minute; the following ones are dropped and reported.
pub const MAX_SPAWN_PER_MINUTE: usize = 20;
/// Longest line given to `on_output_line` (bytes, cut on a character boundary).
pub const MAX_LINE: usize = 4096;
/// Maximum size of a plugin file.
pub const MAX_FILE: u64 = 256 * 1024;

#[cfg(test)]
mod tests;
