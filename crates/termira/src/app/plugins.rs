//! Plugins: commands from `[[plugins]]` (or `run:COMMAND` on a key) launched in the background, without a terminal, with the context
//! of the active pane: `TERMIRA_PANE`, `TERMIRA_SOCKET`, `TERMIRA_CWD` and the pane's current directory. With `terminal = "split"`,
//! `"tab"` or `"float"`, the command runs instead in a terminal pane (like kitty's kittens) in the active pane's directory, and the
//! pane closes when the command ends (`close_on_exit` of the profile).
//! A plugin then drives the application through `termira msg …` (open a pane, send text, read the screen…): it is
//! the control API, with its safeguards, that is authoritative. The command comes from YOUR configuration, never from a program's output.

use std::process::{Command, Stdio};

use super::{App, SpawnReq};
use crate::ui::{Cmd, Item, Overlay};

/// One entry per `[[plugins]]` (in the file's order), for the plugin palette and the right-click menu: the name, the
/// description (or the start of the command), and the command to run.
pub(crate) fn plugin_items(plugins: &[termira_config::Plugin]) -> Vec<Item> {
    plugins.iter().map(|p| Item::new(p.name.clone(), p.description.clone().unwrap_or_else(|| p.command.chars().take(50).collect()), Cmd::Plugin(p.command.clone(), p.terminal))).collect()
}

impl App {
    /// `plugins` action: palette of the configured plugins.
    pub(crate) fn plugins_open(&mut self) {
        if self.cfg.plugins.is_empty() {
            return self.toast("No plugin: describe them with [[plugins]] in the configuration (see docs/PLUGINS.md)");
        }
        let items = plugin_items(&self.cfg.plugins);
        let filtered: Vec<usize> = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Plugins".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    /// Runs a plugin command where its `terminal` says.
    pub(crate) fn launch_plugin(&mut self, command: &str, terminal: termira_config::PluginTerminal) {
        use termira_config::PluginTerminal as T;
        let focus = self.focused_id();
        let cwd = focus.and_then(|id| self.panes.get(&id)).and_then(|p| p.session.cwd()).filter(|d| d.is_dir());
        let profile = focus.and_then(|id| self.panes.get(&id)).map(|p| p.profile.clone());
        let req = SpawnReq { argv: Some(vec!["sh".into(), "-c".into(), command.to_string()]), cwd, profile, ..SpawnReq::default() };
        match terminal {
            T::None => self.run_plugin(command),
            T::Split => {
                self.split(termira_layout::Orientation::Horizontal, req, None);
            }
            T::Tab => {
                self.new_tab(req);
            }
            T::Float => {
                self.open_float(req);
            }
        }
        self.request_redraw();
    }

    /// Opens a floating pane over the active tab (one per tab: the existing one gets the focus instead).
    pub(crate) fn open_float(&mut self, req: SpawnReq) -> Option<u64> {
        let tab = self.ws.active;
        if let Some(f) = self.ws.tabs.get(tab).and_then(|t| t.floating) {
            self.focus_pane(f);
            self.toast("A floating pane is already open in this tab");
            return None;
        }
        let id = self.ws.alloc();
        if !self.ws.tabs.get_mut(tab)?.set_floating(id) {
            return None;
        }
        self.layout();
        match self.spawn_pane(id, req) {
            Ok(()) => {
                self.layout();
                self.after_structure_change();
                Some(id)
            }
            Err(e) => {
                self.ws.tabs[tab].close(id);
                self.layout();
                self.toast(e);
                None
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str, command: &str, description: Option<&str>) -> termira_config::Plugin {
        termira_config::Plugin { name: name.into(), command: command.into(), description: description.map(Into::into), terminal: termira_config::PluginTerminal::None }
    }

    #[test]
    fn one_item_per_plugin_in_file_order() {
        let long = "x".repeat(80);
        let v = plugin_items(&[plugin("Wustamp", "termira msg split vertical --cmd wustamp", Some("Open the player")), plugin("Next", &long, None)]);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].label.as_str(), v[0].hint.as_str()), ("Wustamp", "Open the player"));
        assert_eq!(v[0].cmd, Some(Cmd::Plugin("termira msg split vertical --cmd wustamp".into(), termira_config::PluginTerminal::None)));
        assert_eq!(v[1].label, "Next");
        assert_eq!(v[1].hint.chars().count(), 50, "without a description, the start of the command");
        assert!(v.iter().all(|i| i.sub.is_empty() && i.selectable()));
        assert!(plugin_items(&[]).is_empty());
    }
}
