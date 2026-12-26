//! Named layouts, session save and restore, configuration reload, new window.

use std::collections::HashMap;
use std::path::PathBuf;

use termira_config::keys::KeyMap;
use termira_config::Config;
use termira_layout::{Tab, Workspace};
use termira_term::hints::Detector;

use super::{App, SpawnReq, expand_tilde};
use crate::ui::{Overlay, PromptKind};
use crate::session_file::{SavedPane, SavedSession};

impl App {
    pub fn open_layout(&mut self, name: &str) -> Result<(), String> {
        let spec = self.cfg.layouts.get(name).cloned().ok_or_else(|| format!("unknown layout `{name}` (see `termira config list-layouts`)"))?;
        let first_new = self.ws.tabs.len();
        for t in &spec.tabs {
            let Some(root) = &t.root else { continue };
            let alloc = |ws: &mut Workspace| ws.alloc();
            let mut ids: Vec<u64> = Vec::new();
            let count = root.pane_count();
            for _ in 0..count {
                ids.push(alloc(&mut self.ws));
            }
            let mut it = ids.clone().into_iter();
            let (node, panes) = root.build(&mut || it.next().expect("allocated"));
            let mut tab = Tab::from_node(node);
            tab.title = t.title.clone();
            if let Some((fid, _)) = panes.iter().find(|(_, s)| s.focus == Some(true)) {
                tab.focus = *fid;
            }
            self.ws.push_tab(tab);
            self.layout();
            for (id, ps) in panes {
                let req = SpawnReq {
                    profile: ps.profile.clone(),
                    cwd: ps.cwd.as_ref().map(|c| expand_tilde(c)),
                    argv: ps.command.as_ref().map(|c| vec!["sh".into(), "-c".into(), c.clone()]),
                    title: ps.title.clone(),
                    group: ps.group.clone(),
                    send: ps.send.clone(),
                    ..Default::default()
                };
                self.spawn_pane(id, req)?;
            }
        }
        if self.ws.tabs.len() > first_new {
            self.ws.active = first_new;
        }
        self.layout();
        self.after_structure_change();
        Ok(())
    }

    /// `layout-save`: asks for the layout name.
    pub fn layout_save_prompt(&mut self) {
        self.overlay = Overlay::Prompt { label: "Save the current layout as (letters, digits, - and _):".into(), text: String::new(), kind: PromptKind::SaveLayout, back: 0 };
        self.request_redraw();
    }

    /// Saves the current tabs and splits into `layouts/NAME.toml` (one file per layout, never overwritten), then reloads.
    pub fn layout_save(&mut self, name: &str) {
        let ok = !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !ok {
            return self.toast("Layout name: letters, digits, - and _ only");
        }
        if self.cfg.layouts.contains_key(name) {
            return self.toast(format!("Layout `{name}` already exists (remove layouts/{name}.toml or pick another name)"));
        }
        let focus = self.focused_id();
        let tabs: Vec<termira_layout::TabSpec> = self
            .ws
            .tabs
            .iter()
            .map(|t| {
                let spec = |id: u64| {
                    let p = self.panes.get(&id);
                    termira_layout::PaneSpec {
                        cwd: p.and_then(|p| p.session.cwd()).map(|c| c.to_string_lossy().into_owned()),
                        profile: p.map(|p| p.profile.clone()).filter(|n| *n != self.cfg.default_profile),
                        title: p.and_then(|p| p.custom_title.clone()),
                        group: p.and_then(|p| p.group.clone()),
                        focus: (t.focus == id || focus == Some(id)).then_some(true),
                        ..Default::default()
                    }
                };
                termira_layout::TabSpec { title: t.title.clone(), root: Some(termira_layout::Spec::from_node(&t.root, &spec)) }
            })
            .collect();
        if tabs.is_empty() {
            return;
        }
        let layout = termira_layout::LayoutSpec { description: Some("saved from the running window".into()), tabs };
        let text = termira_toml::to_string(&termira_toml::ToToml::to_toml(&layout));
        let dir = self.cfg_path.parent().unwrap_or(std::path::Path::new(".")).join("layouts");
        let file = dir.join(format!("{name}.toml"));
        let res = std::fs::create_dir_all(&dir).and_then(|_| std::fs::OpenOptions::new().write(true).create_new(true).open(&file)).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
        match res {
            Ok(()) => {
                self.reload_config(false);
                self.toast(format!("Layout `{name}` saved: {}", file.display()));
            }
            Err(e) => self.toast(format!("Cannot save the layout: {e}")),
        }
    }

    pub fn session_path(&self) -> PathBuf {
        self.cli.session.clone().unwrap_or_else(|| termira_config::state_dir().join("session.toml"))
    }

    /// Where this window records its session: the first window's file, or `session-N.toml` for window N (daemon-tree windows only).
    fn window_session_file(&self) -> PathBuf {
        super::mux_tree::window_session_path(&self.session_path(), self.window_index)
    }

    pub fn save_session(&mut self) {
        // The first window always records itself; the others only when their layout is a daemon tree (the only thing restorable for them).
        if !self.started || (self.window_index != 0 && self.mux_tree_name().is_none()) {
            return;
        }
        if self.ws.tabs.is_empty() {
            if self.window_index != 0 {
                let _ = std::fs::remove_file(self.window_session_file());
            }
            return;
        }
        let save_text = self.cfg.session.save_scrollback;
        let max = self.cfg.session.max_saved_lines;
        // A floating tool pane ends with its program: it is not saved.
        let ws = self.ws.without_floating();
        let panes: Vec<SavedPane> = ws
            .all_panes()
            .into_iter()
            .filter_map(|id| {
                let p = self.panes.get(&id)?;
                Some(SavedPane {
                    id,
                    cwd: p.session.cwd().map(|c| c.to_string_lossy().into_owned()),
                    title: p.custom_title.clone(),
                    group: p.group.clone(),
                    profile: Some(p.profile.clone()),
                    keeper: p.session.keeper_name().map(str::to_string),
                    readonly: p.readonly,
                    scrollback: save_text.then(|| p.session.text_for_save(Some(max))).filter(|t| !t.is_empty()),
                })
            })
            .collect();
        let s = SavedSession { version: 1, workspace: ws, panes, mux_tree: self.mux_tree_name() };
        match s.to_toml() {
            Ok(t) => {
                if let Err(e) = crate::session_file::write_atomic(&self.window_session_file(), &t) {
                    eprintln!("termira: cannot save session: {e}");
                }
            }
            Err(e) => eprintln!("termira: cannot serialise session: {e}"),
        }
    }

    pub fn restore_session(&mut self) -> bool {
        let path = self.session_path();
        let Ok(text) = std::fs::read_to_string(&path) else { return false };
        let saved = match SavedSession::from_toml(&text) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("termira: ignoring unreadable session {}: {e}", path.display());
                return false;
            }
        };
        if saved.workspace.tabs.is_empty() {
            return false;
        }
        if self.cfg.general.persistence == termira_config::PersistenceBackend::Mux && self.mux_tree_restore(&saved) {
            if let Some(own) = self.mux_tree_name() {
                self.mux_tree_queue_windows(&own);
            }
            return true;
        }
        self.ws = saved.workspace.clone();
        self.layout();
        let ids = self.ws.all_panes();
        for id in ids {
            let sp = saved.pane(id).cloned().unwrap_or_default();
            let req = SpawnReq {
                profile: sp.profile.clone(),
                cwd: if self.cfg.session.restore_cwd { sp.cwd.as_ref().map(PathBuf::from) } else { self.profile_start_dir(sp.profile.as_deref()) },
                title: sp.title.clone(),
                group: sp.group.clone(),
                restore_text: sp.scrollback.clone().map(|t| format!("{t}\n")),
                readonly: sp.readonly,
                keeper: sp.keeper.clone().filter(|k| !k.contains('#')),
                ..Default::default()
            };
            if let Err(e) = self.spawn_pane(id, req) {
                eprintln!("termira: {e}");
                self.ws.close_pane(id);
            }
        }
        if self.ws.tabs.is_empty() {
            return false;
        }
        self.layout();
        true
    }

    pub fn reload_config(&mut self, announce: bool) {
        match Config::load_with_rules(&self.cfg_path).or_else(|e| if self.cfg_path.exists() { Err(e) } else { Ok((Config::default(), Vec::new())) }) {
            Ok((c, rules)) => {
                self.auto_rules = rules;
                for p in self.panes.values_mut() {
                    p.auto_seen = None;
                }
                self.keymap = c.keymap().unwrap_or_else(|_| KeyMap::defaults());
                let rules: Vec<(String, String)> = c.hints.rules.iter().map(|r| (r.name.clone(), r.regex.clone())).collect();
                self.detector = Detector::new(&rules).unwrap_or_default();
                self.titlebars = c.window.pane_titlebars;
                let old = std::mem::replace(&mut self.cfg, c);
                self.follow_changed_settings(&old);
                self.scripts = None;
                self.scripting_init();
                self.refresh_theme();
                self.apply_font();
                #[cfg(feature = "gpu")]
                if let Some(g) = &mut self.gpu {
                    crate::gpu::apply_shader(g, &self.cfg.window.shader);
                }
                self.apply_translucency();
                for p in self.panes.values_mut() {
                    p.hints_stale = true;
                }
                if announce {
                    self.toast("Configuration reloaded");
                }
                // The settings window shows the values it read: after a change made elsewhere (the file, another window),
                // rebuild it so ← → and the check boxes start from the value really in force.
                if matches!(self.overlay, crate::ui::Overlay::Settings(_))
                    && let crate::ui::Overlay::Settings(st) = std::mem::replace(&mut self.overlay, crate::ui::Overlay::None)
                {
                    let status = st.status.clone();
                    self.settings_saved = Some(st);
                    self.settings_show(status);
                }
            }
            // Keep the running configuration when the new file is broken.
            Err(e) => self.toast(format!("Configuration not reloaded: {e}")),
        }
        self.request_redraw();
    }

    /// After a reload: what was read only once, or overridden by an action, follows the new values that changed.
    fn follow_changed_settings(&mut self, old: &Config) {
        let changed = |f: &dyn Fn(&termira_config::Profile) -> String| old.profiles.values().map(f).ne(self.cfg.profiles.values().map(f)) || old.profiles.len() != self.cfg.profiles.len();
        if changed(&|p| p.block_gutter.to_string()) {
            self.gutter_forced = None;
        }
        if changed(&|p| p.block_timestamps.to_string()) {
            self.times_forced = None;
        }
        if changed(&|p| p.line_timestamps.to_string()) {
            self.line_times_forced = None;
        }
        if changed(&|p| format!("{:?}", p.scrollbar)) {
            self.scrollbar_forced = None;
        }
        // `toggle-status-bar` holds until the file changes `enabled`; the text set by `msg set-status` or a script stays.
        if old.window.status_bar.enabled != self.cfg.window.status_bar.enabled {
            self.status_forced = None;
        }
        let (a, n) = (&old.agents, &self.cfg.agents);
        if (a.enabled, a.sidebar) != (n.enabled, n.sidebar) {
            self.sidebar_on = n.enabled && n.sidebar;
        }
        if old.window.borderless != self.cfg.window.borderless
            && let Some(w) = &self.window
        {
            w.set_decorations(!(self.cfg.window.borderless || self.cli.borderless || self.cli.quake));
        }
    }

    /// Opens a new window **in this process** (the main loop creates it on the next turn): it shares the configuration, the event loop
    /// and the process clipboard, but has its own panes, tabs and window.
    pub fn spawn_window(&mut self) {
        let cwd = self.focused_pane().and_then(|p| p.session.cwd());
        self.new_window_request = Some(cwd);
    }

    /// `detach-tab` action: the main loop will move the active tab into a new window (refused if it is the only tab).
    pub fn detach_tab_request(&mut self) {
        if self.ws.tabs.len() > 1 {
            self.detach_request = true;
        }
    }

    /// Removes the active tab with its panes (their programs keep running) to hand it to another window.
    pub fn take_active_tab(&mut self) -> Option<(termira_layout::Tab, HashMap<u64, super::PaneState>)> {
        if self.ws.tabs.len() < 2 {
            return None;
        }
        let i = self.ws.active.min(self.ws.tabs.len() - 1);
        let ids = self.ws.tabs[i].panes();
        let mut moved = HashMap::new();
        for id in ids {
            if let Some(p) = self.panes.remove(&id) {
                moved.insert(id, p);
            }
        }
        let tab = self.ws.tabs.remove(i);
        self.mux_tree_handoff(&tab.panes());
        if self.ws.active >= self.ws.tabs.len() {
            self.ws.active = self.ws.tabs.len() - 1;
        }
        self.layout();
        self.after_structure_change();
        Some((tab, moved))
    }

    /// `move-pane-to-next-window` / `move-pane-to-prev-window`: the main loop will hand the pane to the neighbouring window.
    pub fn move_pane_window_request(&mut self, id: u64, forward: bool) {
        if self.open_windows < 2 {
            self.toast("Only one window is open");
        } else if self.tmux_attached() {
            self.toast("A tmux pane cannot move to another window");
        } else if self.ws.all_panes().len() < 2 {
            self.toast("This is the only pane of the window: use detach-tab or close the window");
        } else if self.panes.contains_key(&id) {
            self.pane_window_request = Some((id, forward));
        }
    }

    /// Removes pane `id` from this window, its program still running (scrollback included), to hand it to another window.
    pub fn take_pane(&mut self, id: u64) -> Option<super::PaneState> {
        let p = self.panes.remove(&id)?;
        self.mux_tree_handoff(&[id]);
        self.ws.close_pane(id);
        self.layout();
        self.after_structure_change();
        Some(p)
    }

    /// Receives a pane from another window: it splits the focused pane of the active tab and takes the focus.
    pub fn receive_pane(&mut self, id: u64, pane: super::PaneState) {
        self.panes.insert(id, pane);
        let focus = self.ws.tab().focus;
        let o = termira_layout::Orientation::Horizontal;
        if !self.ws.tab_mut().split(focus, o, id, false) {
            self.ws.tabs.push(termira_layout::Tab::new(id));
            self.ws.active = self.ws.tabs.len() - 1;
        }
        self.ws.tab_mut().focus = id;
        self.layout();
        self.after_structure_change();
    }

    // ---- remote control ----------------------------------------------------------------
}
