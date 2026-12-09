//! "Agent" submenu of the context menu: launch a command-line agent, act on the agent of the focused pane, agent settings.

use termira_agent::context::Context;
use termira_agent::launch::{self, Place};
use termira_agent::state::{AgentKind, AgentState};
use termira_config::keys::Action;
use termira_layout::Orientation;

use super::{App, SpawnReq};
use crate::ui::{Cmd, Item};

/// What the submenu shows, gathered from the app so that the menu itself can be tested.
pub(crate) struct MenuInput<'a> {
    /// Built-in launchers that are installed: (label, full path of their program).
    pub builtin: Vec<(&'static str, String)>,
    /// `[[launch_menu]]` entries whose command starts an agent (name, command).
    pub user: Vec<(String, String)>,
    pub place: Place,
    pub enabled: bool,
    pub sidebar_on: bool,
    pub notifications: bool,
    /// Summary of the focused pane's agent, if one is tracked.
    pub focused: Option<String>,
    pub any_waiting: bool,
    pub chords: &'a dyn Fn(Action) -> String,
}

/// One level only: the context menu opens a single level of submenus.
pub(crate) fn build(m: &MenuInput) -> Vec<Item> {
    let it = |label: &str, a: Action| Item::new(label, (m.chords)(a), Cmd::Action(a));
    let mut items: Vec<Item> = m.builtin.iter().map(|(label, path)| Item::new(format!("Launch {label}"), path.clone(), Cmd::LaunchAgent { command: path.clone(), installed: true })).collect();
    for (name, cmd) in &m.user {
        items.push(Item::new(format!("Launch {name}"), cmd.clone(), Cmd::LaunchAgent { command: cmd.clone(), installed: true }));
    }
    if items.is_empty() {
        items.push(Item::heading("No agent found (see docs/AGENTS.md)"));
    }
    items.push(Item::separator());
    for p in Place::ALL {
        items.push(Item::new(format!("Open in: {}", p.label().to_lowercase()), "", Cmd::SetAgentPlace(p)).checked(p == m.place));
    }
    items.push(Item::separator());
    if m.enabled {
        if let Some(s) = &m.focused {
            items.push(Item::new("Copy the agent context", s.clone(), Cmd::CopyAgentContext));
        }
        items.push(it("Send the last block to an agent…", Action::SendBlockToAgent));
        if m.any_waiting {
            items.push(Item::new("Go to the next waiting agent", "", Cmd::NextWaitingAgent));
        }
        items.push(Item::separator());
    }
    items.push(it("New worktree for a task…", Action::AgentWorktreeNew));
    items.push(it("Show the worktree diff", Action::AgentWorktreeDiff));
    items.push(it("Remove the worktree…", Action::AgentWorktreeRemove));
    items.push(Item::separator());
    items.push(Item::new("Track agents", "", Cmd::ToggleAgentSetting("agents.enabled")).checked(m.enabled));
    if m.enabled {
        items.push(it("Agent sidebar", Action::ToggleAgentSidebar).checked(m.sidebar_on));
        items.push(Item::new("Desktop notifications", "", Cmd::ToggleAgentSetting("agents.desktop_notifications")).checked(m.notifications));
    }
    items.push(Item::new("Agent settings…", "", Cmd::AgentSettings));
    items
}

impl App {
    /// Entries of the "Agent" submenu.
    pub(crate) fn agent_menu(&self) -> Vec<Item> {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let path = launch::search_path(&|k| std::env::var_os(k), launch::login_env(), home.as_deref());
        let builtin = launch::installed(&path).into_iter().map(|(l, p)| (l.label, p.display().to_string())).collect();
        let user = self.cfg.launch_menu.iter().filter(|e| AgentKind::detect(&e.command).is_some()).map(|e| (e.name.clone(), e.command.clone())).collect();
        let focused = self.focused_id().and_then(|id| self.agent_context(id)).map(|c| c.summary());
        let chords = |a: Action| self.chords(a);
        build(&MenuInput {
            builtin,
            user,
            place: self.agent_place,
            enabled: self.cfg.agents.enabled,
            sidebar_on: self.sidebar_on,
            notifications: self.cfg.agents.desktop_notifications,
            focused,
            any_waiting: self.waiting_agents().next().is_some(),
            chords: &chords,
        })
    }

    /// Starts an agent where `agent_place` says, in the directory of the focused pane.
    pub(crate) fn launch_agent(&mut self, command: String, installed: bool) {
        if !installed {
            return self.toast(format!("{command}: not found in PATH, install it first"));
        }
        // A full path from the built-in list runs as is (and is recognised by its name); a user command goes through sh.
        // The agent gets the same search path as the menu: a program installed by Homebrew, npm or nvm often needs `node` or
        // others from there too, which a desktop session's PATH may not list.
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let path = launch::search_path(&|k| std::env::var_os(k), launch::login_env(), home.as_deref());
        let env_path = format!("PATH={}", path.to_string_lossy());
        let mut argv = if std::path::Path::new(&command).is_absolute() { vec![command] } else { vec!["sh".into(), "-c".into(), command] };
        if cfg!(unix) {
            argv.splice(0..0, ["env".to_string(), env_path]);
        }
        let cwd = self.focused_pane().and_then(|p| p.session.cwd());
        let req = SpawnReq { argv: Some(argv), cwd, ..Default::default() };
        let opened = match self.agent_place {
            Place::SplitRight => self.split(Orientation::Vertical, req, None),
            Place::SplitDown => self.split(Orientation::Horizontal, req, None),
            Place::NewTab => self.new_tab(req),
        };
        if opened.is_none() {
            self.toast("Could not open a pane for the agent");
        }
    }

    fn agent_context(&self, id: u64) -> Option<Context> {
        if !self.cfg.agents.enabled {
            return None;
        }
        let a = self.agents.agents.get(&id).filter(|a| !a.exited)?;
        Some(Context::build(a, &self.screen_lines(id), self.agents.now_ms()))
    }

    /// Copies the summary of the focused pane's agent and its last screen lines.
    pub(crate) fn copy_agent_context(&mut self) {
        let Some(id) = self.focused_id() else { return };
        let Some(c) = self.agent_context(id) else { return self.toast("No agent in this pane") };
        let lines = self.screen_lines(id);
        let tail: Vec<&str> = lines.iter().map(|l| l.trim_end()).filter(|l| !l.is_empty()).rev().take(20).collect();
        let mut text = c.summary();
        text.push_str("\n\n");
        text.push_str(&tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
        let text = termira_agent::text::strip_controls(&text);
        self.clip.set(&text, false);
        self.remember_clip(text);
        self.toast("Agent context copied");
    }

    fn waiting_agents(&self) -> impl Iterator<Item = u64> + '_ {
        self.agents.agents.values().filter(move |a| self.cfg.agents.enabled && !a.exited && a.state == AgentState::Blocked && self.panes.contains_key(&a.pane)).map(|a| a.pane)
    }

    /// Focuses the next agent (after the focused pane, by pane number) that waits for the user.
    pub(crate) fn next_waiting_agent(&mut self) {
        let mut ids: Vec<u64> = self.waiting_agents().collect();
        ids.sort_unstable();
        let cur = self.focused_id().unwrap_or(0);
        match ids.iter().find(|&&i| i > cur).or(ids.first()) {
            Some(&id) => {
                self.focus_pane(id);
                self.request_redraw();
            }
            None => self.toast("No agent is waiting"),
        }
    }

    /// Flips a boolean `[agents]` setting in the configuration file (comments kept) and reloads.
    pub(crate) fn toggle_agent_setting(&mut self, key: &str) {
        let now = match key {
            "agents.enabled" => self.cfg.agents.enabled,
            "agents.desktop_notifications" => self.cfg.agents.desktop_notifications,
            _ => return,
        };
        match termira_config::edit_file::set_key(&self.cfg_path, key, &(!now).to_string()) {
            Ok(_) => {
                self.reload_config(false);
                self.toast(format!("{key} = {}", !now));
            }
            Err(e) => self.toast(format!("{key}: {}", e.lines().next().unwrap_or("cannot write the configuration"))),
        }
    }

    /// Opens the settings window on its "Agents" page.
    pub(crate) fn agent_settings(&mut self) {
        let title = termira_config::schema::Category::Agents.title();
        self.settings_goto = Some(title.to_string());
        self.settings_show(String::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(chords: &'a dyn Fn(Action) -> String) -> MenuInput<'a> {
        MenuInput {
            builtin: vec![("Claude Code", "/u/bin/claude".into()), ("Kiro CLI", "/u/.local/bin/kiro-cli".into())],
            user: vec![],
            place: Place::SplitRight,
            enabled: false,
            sidebar_on: false,
            notifications: true,
            focused: None,
            any_waiting: false,
            chords,
        }
    }

    fn labels(v: &[Item]) -> Vec<&str> {
        v.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn launch_lists_only_installed_agents() {
        let ch = |_| String::new();
        let m = build(&input(&ch));
        assert!(m.iter().all(|i| i.sub.is_empty()), "one level only");
        assert_eq!(m[0].label, "Launch Claude Code");
        assert_eq!(m[0].cmd, Some(Cmd::LaunchAgent { command: "/u/bin/claude".into(), installed: true }));
        assert_eq!(m[1].label, "Launch Kiro CLI");
        assert_eq!(m[1].hint, "/u/.local/bin/kiro-cli");
        assert!(!labels(&m).iter().any(|l| l.contains("Codex")));
        let mut none = input(&ch);
        none.builtin.clear();
        assert!(build(&none)[0].label.starts_with("No agent found"));
        let place: Vec<&Item> = m.iter().filter(|i| matches!(i.cmd, Some(Cmd::SetAgentPlace(_)))).collect();
        assert_eq!(place.len(), 3);
        assert_eq!(place.iter().filter(|i| i.checked == Some(true)).count(), 1);
        assert_eq!(place[0].checked, Some(true));
    }

    #[test]
    fn tracking_off_hides_the_pane_actions() {
        let ch = |_| String::new();
        let off = build(&input(&ch));
        assert!(!labels(&off).contains(&"Send the last block to an agent…"));
        assert!(!labels(&off).contains(&"Agent sidebar"));
        let track = off.iter().find(|i| i.label == "Track agents").unwrap();
        assert_eq!(track.checked, Some(false));
        assert_eq!(off.last().unwrap().label, "Agent settings…");
        let mut i = input(&ch);
        i.enabled = true;
        i.focused = Some("Claude Code · pane 3 · 1 s".into());
        i.any_waiting = true;
        i.user = vec![("Claude (plan)".into(), "claude --permission-mode plan".into())];
        let on = build(&i);
        for l in ["Copy the agent context", "Go to the next waiting agent", "Agent sidebar", "Desktop notifications", "Launch Claude (plan)"] {
            assert!(labels(&on).contains(&l), "{l}");
        }
        let user = on.iter().find(|i| i.label == "Launch Claude (plan)").unwrap();
        assert_eq!(user.cmd, Some(Cmd::LaunchAgent { command: "claude --permission-mode plan".into(), installed: true }));
    }
}
