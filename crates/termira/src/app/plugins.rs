//! Plugins: commands from `[[plugins]]` (or `run:COMMAND` on a key) launched in the background, without a terminal, with the context
//! of the active pane: `TERMIRA_PANE`, `TERMIRA_SOCKET`, `TERMIRA_CWD` and the pane's current directory.
//! A plugin then drives the application through `termira msg …` (open a pane, send text, read the screen…): it is
//! the control API, with its safeguards, that is authoritative. The command comes from YOUR configuration, never from a program's output.

use std::process::{Command, Stdio};

use super::App;
use crate::ui::{Cmd, Item, Overlay};

impl App {
    /// `plugins` action: palette of the configured plugins.
    pub(crate) fn plugins_open(&mut self) {
        if self.cfg.plugins.is_empty() {
            return self.toast("No plugin: describe them with [[plugins]] in the configuration (see docs/PLUGINS.md)");
        }
        let items: Vec<Item> = self.cfg.plugins.iter().map(|p| Item::new(p.name.clone(), p.description.clone().unwrap_or_else(|| p.command.chars().take(50).collect()), Cmd::Plugin(p.command.clone()))).collect();
        let filtered: Vec<usize> = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Plugins".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    pub(crate) fn run_plugin(&mut self, command: &str) {
        let pane = self.focused_id();
        let cwd = pane.and_then(|id| self.panes.get(&id)).and_then(|p| p.session.cwd()).filter(|d| d.is_dir());
        let mut c = Command::new("sh");
        c.arg("-c").arg(command).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c.env("TERMIRA_SOCKET", &self.socket_path);
        if let Some(id) = pane {
            c.env("TERMIRA_PANE", id.to_string());
        }
        if let Some(d) = &cwd {
            c.env("TERMIRA_CWD", d).current_dir(d);
        }
        match c.spawn() {
            Ok(mut child) => {
                // No waiting: a plugin may run for a long time. A thread collects the exit code so no zombie is left.
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(e) => self.toast(format!("plugin: {e}")),
        }
    }
}
