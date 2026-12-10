//! Selection overlays: help, command palette, tab switcher, clipboard history, context menu.


use termira_config::keys::Action;

use super::{App, SpawnReq, expand_tilde};
use crate::ui::{Item, Cmd, Overlay};
use termira_ipc::BroadcastMode;

impl App {
    pub fn open_help(&mut self) {
        let items: Vec<Item> = Action::ALL
            .iter()
            .filter_map(|a| {
                let ch = self.keymap.chords_for(*a);
                (!ch.is_empty()).then(|| Item::new(format!("{}  —  {}", a.name(), a.doc()), ch.join(", "), Cmd::Action(*a)))
            })
            .collect();
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Key bindings".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    pub fn open_attach_palette(&mut self) {
        let mine: std::collections::HashSet<String> = self.panes.values().filter_map(|p| p.session.keeper_name().map(str::to_string)).collect();
        let items: Vec<Item> = if self.cfg.general.persistence == termira_config::PersistenceBackend::Mux {
            if self.mux.is_none() {
                let hub = super::mux_pane::MuxHub::connect_existing().ok();
                self.mux = hub.map(|h| self.adopt_hub(h));
            }
            self.mux
                .as_ref()
                .map(|h| h.session_infos())
                .unwrap_or_default()
                .into_iter()
                .filter(|s| !mine.contains(&s.name))
                .map(|s| {
                    let what = if s.attached > 0 { format!("attached elsewhere ({})", s.attached) } else { "detached".to_string() };
                    Item::new(format!("{}  —  {} pane(s)", s.name, s.panes), what, Cmd::Attach(s.name))
                })
                .collect()
        } else {
            termira_term::keeper::list()
                .into_iter()
                .filter(|k| !mine.contains(&k.name))
                .map(|k| {
                    let what = if k.status.busy { format!("running {}", k.status.foreground) } else { "idle".into() };
                    let cwd = termira_term::pty::process_cwd(k.status.child_pid).map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
                    Item::new(format!("{}  —  {what}  {cwd}", k.name), "detached", Cmd::Attach(k.name))
                })
                .collect()
        };
        if items.is_empty() {
            self.toast("No detached persistent session (start one with --persistent or `persistent = true` in a profile)");
            return;
        }
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Attach".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    pub fn open_clip_history(&mut self) {
        let items: Vec<Item> = self
            .clip_history
            .iter()
            .map(|t| {
                let one = t.lines().next().unwrap_or("").to_string();
                let more = if t.lines().count() > 1 { format!("  (+{} lines)", t.lines().count() - 1) } else { String::new() };
                Item::new(format!("{one}{more}"), "", Cmd::Paste(t.clone()))
            })
            .collect();
        if items.is_empty() {
            self.toast("Nothing copied yet in this window");
            return;
        }
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Clipboard history".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    pub fn open_tab_navigator(&mut self) {
        let items: Vec<Item> = (0..self.ws.tabs.len())
            .map(|i| {
                let t = &self.ws.tabs[i];
                let title = t.title.clone().unwrap_or_else(|| self.display_title(t.focus));
                Item::new(format!("{}  {title}", i + 1), format!("{} pane(s)", t.root.count()), Cmd::GotoTab(i))
            })
            .collect();
        let filtered = (0..items.len()).collect();
        let sel = self.ws.active.min(items.len().saturating_sub(1));
        self.overlay = Overlay::Palette { title: "Tab".into(), query: String::new(), items, filtered, sel };
        self.request_redraw();
    }

    pub fn open_pane_select(&mut self, swap: bool) {
        let ids = self.ws.tab().panes();
        if ids.len() < 2 {
            self.toast("Only one pane in this tab");
            return;
        }
        let labels = crate::ui::hint_labels(ids.len());
        self.overlay = Overlay::PaneSelect { labels: labels.into_iter().zip(ids).collect(), typed: String::new(), swap };
        self.request_redraw();
    }

    pub(super) fn chords(&self, a: Action) -> String {
        self.keymap.chords_for(a).first().cloned().unwrap_or_default()
    }

    pub fn palette_items(&self) -> Vec<Item> {
        let mut v = Vec::new();
        for a in Action::ALL {
            if matches!(a, Action::CommandPalette) {
                continue;
            }
            v.push(Item::new(format!("{}  —  {}", a.name(), a.doc()), self.chords(*a), Cmd::Action(*a)));
        }
        for n in self.cfg.layouts.keys() {
            v.push(Item::new(format!("layout: {n}"), "", Cmd::Layout(n.clone())));
        }
        for n in self.cfg.profiles.keys() {
            v.push(Item::new(format!("new tab with profile: {n}"), "", Cmd::NewTabProfile(n.clone())));
        }
        for n in termira_config::theme::BUILTIN.iter().map(|s| s.to_string()).chain(self.cfg.themes.keys().cloned()) {
            v.push(Item::new(format!("theme: {n}"), "", Cmd::Theme(n)));
        }
        v
    }

    pub fn open_palette(&mut self) {
        let items = self.palette_items();
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Command".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    pub fn open_layout_launcher(&mut self) {
        let items: Vec<Item> = self.cfg.layouts.iter().map(|(n, l)| Item::new(n.clone(), l.description.clone().unwrap_or_default(), Cmd::Layout(n.clone()))).collect();
        if items.is_empty() {
            self.toast("No layouts defined: add [layouts.NAME] to the configuration");
            return;
        }
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Layout".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    pub fn run_cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Action(a) => self.do_action(a),
            Cmd::Layout(n) => {
                if let Err(e) = self.open_layout(&n) {
                    self.toast(e);
                }
            }
            Cmd::NewTabProfile(p) => {
                self.new_tab(SpawnReq { profile: Some(p), ..Default::default() });
            }
            Cmd::Attach(name) => {
                self.new_tab(SpawnReq { keeper: Some(name), ..Default::default() });
            }
            Cmd::ShareRevoke(id) => self.share_revoke(id),
            Cmd::Domain(name) => {
                self.new_tab(SpawnReq { domain: Some(name), ..Default::default() });
            }
            Cmd::Run { command, cwd, profile, persistent } => {
                self.new_tab(SpawnReq {
                    argv: Some(vec!["sh".into(), "-c".into(), command]),
                    cwd: cwd.map(|c| expand_tilde(&c)),
                    profile,
                    persistent: persistent.then_some(true),
                    ..Default::default()
                });
            }
            Cmd::Paste(t) => self.paste_text(t, false),
            Cmd::CopyText(t) => {
                self.clip.set(&t, false);
                self.remember_clip(t);
                self.toast("Copied");
            }
            Cmd::GotoBlock(pane, block) => self.block_goto(pane, block),
            Cmd::NewProfile => self.pref_new_profile(),
            Cmd::NewTheme => self.pref_new_theme(),
            Cmd::DeleteProfile(n) => self.pref_delete_profile(n),
            Cmd::ImportConfig(f) => self.settings_import(&f),
            Cmd::Wizard(step, v) => self.wizard_answer(step, &v),
            Cmd::EditShortcut(a) => self.shortcut_edit(a),
            Cmd::Plugin(c) => self.run_plugin(&c),
            Cmd::Connect(title, launch) => self.connect(title, launch),
            Cmd::SetGroup(g) => self.set_focused_group(g),
            Cmd::DetachPane(id) => self.drop_outside_at(crate::app::Dragged::Pane(id), None),
            Cmd::PrefSet(key, value) => self.settings_write(&key, &value),
            Cmd::LaunchAgent { command, installed } => self.launch_agent(command, installed),
            Cmd::SetAgentPlace(p) => self.agent_place = p,
            Cmd::CopyAgentContext => self.copy_agent_context(),
            Cmd::NextWaitingAgent => self.next_waiting_agent(),
            Cmd::ToggleAgentSetting(k) => self.toggle_agent_setting(k),
            Cmd::AgentSettings => self.agent_settings(),
            Cmd::NewGroup(name) if name.trim().is_empty() => {
                self.overlay = Overlay::Prompt { label: "New group name".into(), text: String::new(), kind: crate::ui::PromptKind::GroupPane, back: 0 };
            }
            Cmd::NewGroup(name) => self.set_focused_group(Some(name.trim().to_string())),
            Cmd::GotoTab(i) => {
                if i < self.ws.tabs.len() {
                    self.ws.active = i;
                }
            }
            Cmd::Theme(t) => {
                if let Some(id) = self.focused_id() {
                    let pname = self.panes.get(&id).map(|p| p.profile.clone()).unwrap_or_else(|| "default".into());
                    let prefers_dark = self.prefers_dark;
                    // The theme of the mode in use is replaced; the other one stays.
                    if let Some(pr) = self.cfg.profiles.get_mut(&pname) {
                        let dark = match pr.color_mode {
                            termira_config::ColorMode::Dark => true,
                            termira_config::ColorMode::Light => false,
                            termira_config::ColorMode::Auto => prefers_dark,
                        };
                        if dark { pr.dark_theme = t } else { pr.light_theme = t }
                    }
                    self.refresh_theme();
                }
            }
        }
        self.request_redraw();
    }

    pub fn context_menu(&mut self, x: i32, y: i32) {
        let k = |a: Action| self.chords(a);
        let it = |label: &str, a: Action| Item::new(label, k(a), Cmd::Action(a));
        let has_sel = self.focused_pane().is_some_and(|p| p.session.term().selection_to_string().is_some_and(|s| !s.is_empty()));
        let readonly = self.focused_pane().is_some_and(|p| p.readonly);
        let bc = |m: BroadcastMode| std::mem::discriminant(&self.broadcast) == std::mem::discriminant(&m);
        let mut items = vec![];
        if has_sel {
            items.push(Item::submenu(
                "Copy",
                vec![it("Copy", Action::Copy), it("Copy as HTML", Action::CopyHtml), it("Copy last output", Action::CopyLastOutput), it("Copy last command", Action::CopyLastCommand)],
            ));
        } else {
            items.push(Item::submenu("Copy", vec![it("Copy last output", Action::CopyLastOutput), it("Copy last command", Action::CopyLastCommand)]));
        }
        items.push(Item::submenu("Paste", vec![it("Paste", Action::Paste), it("Paste selection", Action::PasteSelection)]));
        items.push(Item::separator());
        let mut pane_items = vec![
                it("Split horizontally", Action::SplitHorizontal),
                it("Split vertically", Action::SplitVertical),
                it("Zoom pane", Action::ZoomPane),
                it("Rotate split", Action::RotateSplit),
                it("Swap with next", Action::SwapPaneNext),
                Item::separator(),
                it("Rename pane…", Action::RenamePane),
                it("Read-only", Action::ToggleReadonly).checked(readonly),
                it("Move to a new tab", Action::MovePaneToNewTab),
            ];
        if let Some(f) = self.focused_id()
            && self.ws.all_panes().len() > 1
        {
            pane_items.push(Item::new("Detach into a new window", "or drag its title out", Cmd::DetachPane(f)));
        }
        if self.open_windows > 1 {
            pane_items.push(it("Move to the next window", Action::MovePaneToNextWindow));
            pane_items.push(it("Move to the previous window", Action::MovePaneToPrevWindow));
        }
        pane_items.push(Item::separator());
        pane_items.push(it("Close pane", Action::ClosePane));
        items.push(Item::submenu("Pane", pane_items));
        items.push(Item::submenu(
            "Tab",
            vec![
                it("New tab", Action::NewTab),
                it("Rename tab…", Action::RenameTab),
                it("Move left", Action::MoveTabLeft),
                it("Move right", Action::MoveTabRight),
                it("Detach into a new window", Action::DetachTab),
                Item::separator(),
                it("Close tab", Action::CloseTab),
            ],
        ));
        items.push(Item::submenu(
            "Search and select",
            vec![
                it("Find…", Action::Search),
                it("Search every pane…", Action::GlobalSearch),
                it("Hints (links, paths)…", Action::Hints),
                it("Keyboard selection", Action::KeyboardSelect),
                it("Select all", Action::SelectAll),
            ],
        ));
        let mut bc_items = vec![
            it("To all panes", Action::BroadcastAll).checked(bc(BroadcastMode::All)),
            it("To the tab", Action::BroadcastTab).checked(bc(BroadcastMode::Tab)),
            it("To the group", Action::BroadcastGroup).checked(bc(BroadcastMode::Group)),
            it("Off", Action::BroadcastOff).checked(bc(BroadcastMode::Off)),
            Item::separator(),
        ];
        // Existing groups are chosen with a click: no name to type again.
        let cur = self.focused_pane().and_then(|p| p.group.clone());
        for (g, n) in self.group_names() {
            let on = cur.as_deref() == Some(g.as_str());
            bc_items.push(Item::new(format!("Group {g}"), format!("{n} pane(s)"), Cmd::SetGroup(Some(g))).checked(on));
        }
        bc_items.push(Item::new("New group…", self.chords(Action::GroupPane), Cmd::NewGroup(String::new())));
        if cur.is_some() {
            bc_items.push(Item::new("Leave the group", self.chords(Action::UngroupPane), Cmd::SetGroup(None)));
        }
        bc_items.push(Item::separator());
        bc_items.push(it("Group the tab", Action::GroupTab));
        bc_items.push(it("Group every pane", Action::GroupAll));
        bc_items.push(it("Ungroup every pane", Action::UngroupAll));
        items.push(Item::submenu("Broadcast", bc_items));
        items.push(Item::submenu(
            "Scrollback",
            vec![it("Scroll to top", Action::ScrollTop), it("Scroll to bottom", Action::ScrollBottom), Item::separator(), it("Clear scrollback", Action::ClearScrollback)],
        ));
        items.push(Item::submenu("Agent", self.agent_menu()));
        items.push(Item::separator());
        if self.cfg.assistant.enabled {
            items.push(it("Ask the assistant…", Action::AskAssistant));
        }
        if cfg!(unix) && self.cfg.general.persistence == termira_config::PersistenceBackend::Mux {
            items.push(it("Shared session guests…", Action::ShareGuests));
        }
        // Every `[[plugins]]` of the configuration, read when the menu opens (a plugin added and reloaded shows at once). The right
        // click has focused the pane under the pointer: the plugin gets its context (TERMIRA_PANE, TERMIRA_CWD).
        if !self.cfg.plugins.is_empty() {
            let mut plugin_items = super::plugins::plugin_items(&self.cfg.plugins);
            plugin_items.push(Item::separator());
            plugin_items.push(it("Plugin palette…", Action::Plugins));
            items.push(Item::submenu("Plugins", plugin_items));
        }
        items.push(it("Command palette…", Action::CommandPalette));
        items.push(it("Settings…", Action::Preferences));
        items.push(it("Open the configuration file", Action::OpenConfig));
        let sel = items.iter().position(|i| i.selectable()).unwrap_or(0);
        self.overlay = Overlay::Menu { items, sel, x, y, open: None, sub_sel: 0 };
        self.request_redraw();
    }
}
