//! The plugin API as data: the events a script can handle and the host functions it can call. `termira plugin api` and
//! `cargo run -p xtask -- plugin-api` (which writes `docs/PLUGIN_API.md`) print it, so the documentation follows the code.

use crate::{ALLOWED_ACTIONS, MAX_EFFECTS, MAX_LINE, MAX_SEND, MAX_SPAWN_PER_CALL, MAX_SPAWN_PER_MINUTE, MAX_TEXT, SPLIT_DIRECTIONS};

/// One entry of the API: its call form and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiItem {
    pub name: &'static str,
    pub signature: &'static str,
    pub description: &'static str,
}

const fn item(name: &'static str, signature: &'static str, description: &'static str) -> ApiItem {
    ApiItem { name, signature, description }
}

/// Every event, in the order of [`crate::HANDLERS`].
pub const EVENTS: &[ApiItem] = &[
    item("on_start", "on_start()", "At start-up, and each time the plugin file is (re)loaded."),
    item("on_command_end", "on_command_end(command, ok, seconds)", "A command ended (shell integration, OSC 133): its first line, whether it succeeded, its duration in seconds."),
    item("on_title", "on_title(title)", "A program changed the title of the pane (OSC 0/2)."),
    item("on_bell", "on_bell()", "A program rang the bell."),
    item("on_output_line", "on_output_line(line)", "A finished line of output (not the alternate screen of full-screen programs), cut at 4096 bytes. Beyond 200 lines a second in a window the next ones are skipped, never queued: the display is never slowed down."),
    item("on_pane_open", "on_pane_open(id)", "A pane was created (new tab, split, layout, restored session)."),
    item("on_pane_close", "on_pane_close(id, exit_code)", "A pane was closed; `exit_code` is -1 when it is unknown (closed by hand while running)."),
    item("on_focus", "on_focus(id)", "Another pane got the keyboard focus (also when the tab changes)."),
    item("on_tab", "on_tab(index)", "Another tab became active; `index` is 1 for the first tab."),
    item("on_cwd", "on_cwd(path)", "The directory of the pane changed (OSC 7 from the shell integration)."),
    item("on_ssh", "on_ssh(user, host)", "The program in the foreground became `ssh`; `user` is empty when the command line does not give one."),
    item("on_ssh_end", "on_ssh_end()", "The program in the foreground is no longer `ssh`."),
];

/// Every host function, by group: effects, then read-only facts.
pub const FUNCTIONS: &[ApiItem] = &[
    item("notify", "notify(message)", "Shows a notification in the window (at most one every 3 seconds)."),
    item("log", "log(message)", "A line in the diagnostic log (`termira -d`); `print` and `debug` go there too."),
    item("set_badge", "set_badge(text)", "Badge of the pane; empty removes it."),
    item("set_title", "set_title(text)", "Title of the pane; empty gives back the automatic title."),
    item("set_tab_title", "set_tab_title(text)", "Title of the pane's tab; empty gives back the automatic title."),
    item("set_status", "set_status(left, right)", "Text of the status bar, per side; empty gives back that side's template."),
    item("run_action", "run_action(name)", "Runs a built-in action from the allow-list below (navigation, view, read-only helpers)."),
    item("send_text", "send_text(text)", "Types printable text into the pane (at most 4096 bytes, never Enter, Escape or another control character)."),
    item("split", "split(direction)", "Splits the pane `right` or `down` and starts the profile's shell in the new pane."),
    item("new_tab", "new_tab()", "Opens a new tab with the profile's shell."),
    item("set_profile", "set_profile(name)", "The pane takes another profile of the configuration (colours, font, badge...)."),
    item("open_layout", "open_layout(name)", "Opens the layout `[layouts.NAME]` of the configuration in new tabs."),
    item("pane_id", "pane_id()", "Identifier of the pane the event comes from (-1 for none)."),
    item("cwd", "cwd()", "Directory of that pane, empty when unknown."),
    item("title", "title()", "Title of that pane."),
    item("profile", "profile()", "Profile of that pane."),
];

/// The API as Markdown (`docs/PLUGIN_API.md`).
pub fn api_markdown() -> String {
    let mut s = String::new();
    s.push_str("# Plugin API\n\n");
    s.push_str("Generated from the code by `cargo run -p xtask -- plugin-api` (also `termira plugin api`); do not edit by hand.\n");
    s.push_str("How to write and install a plugin: [PLUGINS.md](PLUGINS.md).\n\n");
    s.push_str("## Events\n\nA plugin handles an event by defining the function of the same name, with exactly these parameters.\n\n");
    s.push_str("| Handler | When |\n|---|---|\n");
    for e in EVENTS {
        s.push_str(&format!("| `{}` | {} |\n", e.signature, e.description));
    }
    s.push_str("\n## Host functions\n\nAll a plugin can do. Each call only records a request; termira checks it again and applies it after the handler returns.\n\n");
    s.push_str("| Function | Effect |\n|---|---|\n");
    for f in FUNCTIONS {
        s.push_str(&format!("| `{}` | {} |\n", f.signature, f.description));
    }
    s.push_str("\n## Limits\n\n");
    s.push_str(&format!("- Text of a notification, badge, title, status or log line: at most {MAX_TEXT} characters, without control, invisible or direction-changing characters.\n"));
    s.push_str(&format!("- `send_text`: at most {MAX_SEND} bytes per call. `on_output_line`: lines cut at {MAX_LINE} bytes.\n"));
    s.push_str(&format!("- At most {MAX_EFFECTS} host calls per handler call.\n"));
    s.push_str(&format!("- `split`, `new_tab`, `open_layout`: at most {MAX_SPAWN_PER_CALL} per handler call and {MAX_SPAWN_PER_MINUTE} per minute and per plugin; `split` directions: {}.\n", SPLIT_DIRECTIONS.join(", ")));
    s.push_str("- `set_profile` and `open_layout` accept only a profile or a layout that exists in the configuration.\n");
    s.push_str("- Operations, call depth, string, array and map sizes and wall-clock time are limited (`[scripting]` timeout_ms and max_operations); 3 failures in a row disable the plugin until its file changes.\n");
    s.push_str("\n## Actions allowed in `run_action`\n\n");
    for a in ALLOWED_ACTIONS {
        s.push_str(&format!("`{a}` "));
    }
    s.push('\n');
    s
}
