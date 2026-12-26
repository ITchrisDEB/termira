//! Runs configuration actions (`Action`) bound to shortcuts.


use termira_config::keys::Action;
use termira_ipc::BroadcastMode;
use termira_layout::{Direction, Orientation, Rect};

use super::{App, SpawnReq};
use crate::ui::{Overlay, PromptKind};

impl App {
    pub fn do_action(&mut self, a: Action) {
        let before = self.ws.active;
        self.do_action_inner(a);
        if self.ws.active != before && a != Action::LastTab {
            self.last_tab = Some(before);
        }
    }

    pub(super) fn do_action_inner(&mut self, a: Action) {
        let Some(win_empty) = Some(self.ws.tabs.is_empty()) else { return };
        if win_empty {
            return;
        }
        let focus = self.focused_id().unwrap_or(0);
        let area = Rect::new(0.0, self.body_area.y as f32, self.body_area.w as f32, self.body_area.h as f32);
        let sep = self.cfg.window.separator_width.max(1.0);
        match a {
            Action::NewWindow => self.spawn_window(),
            Action::DetachTab => self.detach_tab_request(),
            Action::NewTab => {
                self.new_tab(SpawnReq::default());
            }
            Action::CloseTab => self.close_tab_request(self.ws.active, false),
            Action::ClosePane => self.close_pane_request(focus, false),
            Action::SplitHorizontal => {
                self.split(Orientation::Horizontal, SpawnReq::default(), None);
            }
            Action::SplitVertical => {
                self.split(Orientation::Vertical, SpawnReq::default(), None);
            }
            Action::FocusNext => self.ws.tab_mut().focus_cycle(true),
            Action::FocusPrev => self.ws.tab_mut().focus_cycle(false),
            Action::FocusUp => {
                self.ws.tab_mut().focus_dir(Direction::Up, area, sep);
            }
            Action::FocusDown => {
                self.ws.tab_mut().focus_dir(Direction::Down, area, sep);
            }
            Action::FocusLeft => {
                self.ws.tab_mut().focus_dir(Direction::Left, area, sep);
            }
            Action::FocusRight => {
                self.ws.tab_mut().focus_dir(Direction::Right, area, sep);
            }
            Action::ResizeUp => {
                self.ws.tab_mut().resize(focus, Direction::Up, 0.03);
            }
            Action::ResizeDown => {
                self.ws.tab_mut().resize(focus, Direction::Down, 0.03);
            }
            Action::ResizeLeft => {
                self.ws.tab_mut().resize(focus, Direction::Left, 0.03);
            }
            Action::ResizeRight => {
                self.ws.tab_mut().resize(focus, Direction::Right, 0.03);
            }
            Action::EqualizePanes => self.ws.tab_mut().equalize(),
            Action::SwapPaneNext | Action::SwapPanePrev => {
                let order = self.ws.tab().panes();
                if order.len() > 1 {
                    let i = order.iter().position(|p| *p == focus).unwrap_or(0);
                    let j = if a == Action::SwapPaneNext { (i + 1) % order.len() } else { (i + order.len() - 1) % order.len() };
                    self.ws.tab_mut().swap(focus, order[j]);
                }
            }
            Action::RotateSplit => {
                self.ws.tab_mut().rotate(focus);
            }
            Action::ZoomPane => self.ws.tab_mut().toggle_zoom(),
            Action::NextTab => self.ws.switch(true),
            Action::PrevTab => self.ws.switch(false),
            Action::MoveTabLeft => self.ws.move_tab(false),
            Action::MoveTabRight => self.ws.move_tab(true),
            Action::GotoTab(n) => {
                let i = n as usize - 1;
                if i < self.ws.tabs.len() {
                    self.ws.active = i;
                }
            }
            Action::Copy => self.copy_selection(),
            Action::CopyHtml => self.copy_selection_html(),
            Action::Paste => {
                let t = self.clip.get(false);
                self.paste_text(t, false);
            }
            Action::PasteSelection => {
                let t = self.clip.get(true);
                self.paste_text(t, false);
            }
            Action::SelectAll => {
                if let Some(p) = self.panes.get(&focus) {
                    let mut t = p.session.term();
                    use termira_term::index::{Column, Point, Side};
                    use termira_term::selection::{Selection, SelectionType};
                    let top = termira_term::grid::Dimensions::topmost_line(&*t);
                    let bot = termira_term::grid::Dimensions::bottommost_line(&*t);
                    let last = termira_term::grid::Dimensions::last_column(&*t);
                    let mut s = Selection::new(SelectionType::Simple, Point::new(top, Column(0)), Side::Left);
                    s.update(Point::new(bot, last), Side::Right);
                    t.selection = Some(s);
                }
            }
            Action::KeyboardSelect => {
                if let Some(p) = self.panes.get(&focus) {
                    p.session.term().toggle_vi_mode();
                }
            }
            Action::Search => self.search_open(),
            Action::GlobalSearch => self.global_search_open(),
            Action::LayoutSave => self.layout_save_prompt(),
            Action::AgentWorktreeNew => self.worktree_prompt(),
            Action::AskAssistant => self.assistant_ask(),
            Action::ShareGuests => self.open_share_guests(),
            Action::AgentWorktreeDiff => self.worktree_diff(),
            Action::AgentWorktreeRemove => self.worktree_remove_ask(),
            Action::BlockPrev | Action::BlockNext | Action::BlockPrevFailed | Action::BlockNextFailed | Action::BlockFold | Action::BlockUnfold | Action::BlockFoldAll | Action::BlockUnfoldAll | Action::BlockFilter | Action::BlockLabel | Action::BlockNote | Action::BlockMarker | Action::BlockCopyCommand | Action::BlockCopyOutput | Action::BlockCopyBoth | Action::BlockCopyMarkdown | Action::BlockToggleGutter | Action::BlockToggleTimes | Action::ToggleAgentSidebar | Action::SendBlockToAgent => self.block_action(a),
            Action::ToggleTriggers => self.toggle_triggers(),
            Action::CapturedOutputs => self.open_captured_outputs(),
            Action::SearchNext => self.search_step(focus, true),
            Action::SearchPrev => self.search_step(focus, false),
            Action::ClearScrollback => {
                if let Some(p) = self.panes.get(&focus) {
                    p.session.term().grid_mut().clear_history();
                }
            }
            Action::ResetTerminal => {
                if let Some(p) = self.panes.get(&focus) {
                    p.session.write(b"\x1bc");
                }
            }
            Action::ScrollPageUp => self.scroll(focus, termira_term::grid::Scroll::PageUp),
            Action::ScrollPageDown => self.scroll(focus, termira_term::grid::Scroll::PageDown),
            Action::ScrollLineUp => self.scroll(focus, termira_term::grid::Scroll::Delta(1)),
            Action::ScrollLineDown => self.scroll(focus, termira_term::grid::Scroll::Delta(-1)),
            Action::ScrollTop => self.scroll(focus, termira_term::grid::Scroll::Top),
            Action::ScrollBottom => self.scroll(focus, termira_term::grid::Scroll::Bottom),
            Action::PrevPrompt | Action::NextPrompt => self.jump_prompt(focus, a == Action::NextPrompt),
            Action::CopyLastOutput => {
                let out = self.panes.get(&focus).and_then(|p| p.session.last_output());
                match out {
                    Some(t) => {
                        self.clip.set(&t, false);
                        self.toast("Copied output of the last command");
                    }
                    None => self.toast("No command output known: enable the shell integration (termira shell-integration --help)"),
                }
            }
            Action::CopyLastCommand | Action::ExportLastBlock => {
                let text = self.panes.get(&focus).and_then(|p| {
                    let t = p.session.term();
                    let blocks = termira_blocks::Blocks::new(&*t);
                    let id = blocks.last_command()?.id;
                    if a == Action::CopyLastCommand {
                        blocks.command_text(id).ok()
                    } else {
                        let o = termira_blocks::ExportOptions { include_output: true, max_output_lines: Some(200), include_meta: true, include_notes: false };
                        blocks.export_markdown(id, None, &o).ok()
                    }
                });
                match text {
                    Some(t) => {
                        self.clip.set(&t, false);
                        self.remember_clip(t);
                        self.toast("Copied");
                    }
                    None => self.toast("No command known: enable the shell integration (termira shell-integration --help)"),
                }
            }
            Action::FontBigger => {
                self.font_delta += 1.0;
                self.apply_font();
            }
            Action::FontSmaller => {
                self.font_delta -= 1.0;
                self.apply_font();
            }
            Action::FontReset => {
                self.font_delta = 0.0;
                self.apply_font();
            }
            Action::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                if let Some(w) = &self.window {
                    w.set_fullscreen(self.fullscreen.then_some(winit::window::Fullscreen::Borderless(None)));
                }
            }
            Action::ToggleTabBar => {
                let cur = self.tab_bar_visible();
                self.tab_bar_forced = Some(!cur);
            }
            Action::ToggleStatusBar => self.toggle_status_bar(),
            Action::ToggleTitlebars => self.titlebars = !self.titlebars,
            Action::ToggleReadonly => {
                if let Some(p) = self.panes.get_mut(&focus) {
                    p.readonly = !p.readonly;
                }
            }
            Action::BroadcastAll => self.set_broadcast(BroadcastMode::All),
            Action::BroadcastTab => self.set_broadcast(BroadcastMode::Tab),
            Action::BroadcastGroup => self.set_broadcast(BroadcastMode::Group),
            Action::BroadcastOff => self.set_broadcast(BroadcastMode::Off),
            Action::GroupPane => self.open_group_picker(),
            Action::UngroupPane => self.set_focused_group(None),
            Action::RenamePane => {
                let cur = self.panes.get(&focus).and_then(|p| p.custom_title.clone()).unwrap_or_default();
                self.overlay = Overlay::Prompt { label: "Pane title (empty = automatic)".into(), text: cur, kind: PromptKind::RenamePane, back: 0 };
            }
            Action::RenameTab => {
                let cur = self.ws.tab().title.clone().unwrap_or_default();
                self.overlay = Overlay::Prompt { label: "Tab title (empty = automatic)".into(), text: cur, kind: PromptKind::RenameTab, back: 0 };
            }
            Action::InsertPaneName => {
                let t = self.display_title(focus);
                self.send_input(t.as_bytes());
            }
            Action::CommandPalette => self.open_palette(),
            Action::Preferences => self.preferences_open(),
            Action::Plugins => self.plugins_open(),
            Action::InstantReplay => self.replay_open(),
            Action::KeysEditor => self.shortcuts_open(),
            Action::Connections => self.connections_open(),
            Action::TmuxAttach => {
                self.overlay = Overlay::Prompt { label: "tmux session to attach (empty = termira)".into(), text: String::new(), kind: PromptKind::Tmux, back: 0 };
                self.request_redraw();
            }
            Action::SetupWizard => self.wizard_restart(),
            Action::Hints => self.open_hints(),
            Action::LayoutLauncher => self.open_layout_launcher(),
            Action::SaveSession => {
                self.save_session();
                self.toast("Session saved");
            }
            Action::ReloadConfig => self.reload_config(true),
            Action::IncreaseOpacity => self.step_opacity(Some(0.05)),
            Action::DecreaseOpacity => self.step_opacity(Some(-0.05)),
            Action::ResetOpacity => self.step_opacity(None),
            Action::OpenConfig => {
                let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(&self.cfg_path).spawn();
            }
            Action::ToggleWindow => {
                if let Some(w) = &self.window {
                    let vis = w.is_visible().unwrap_or(true);
                    w.set_visible(!vis);
                    if !vis {
                        w.focus_window();
                    }
                }
            }
            Action::TogglePassthrough => {
                self.passthrough = !self.passthrough;
                let msg = if self.passthrough { "Passthrough on: every key goes to the program (same shortcut to leave)" } else { "Passthrough off" };
                self.toast(msg);
                self.request_redraw();
            }
            Action::ToggleLineTimes => {
                let on = !self.line_times_shown(focus);
                self.line_times_forced = Some(on);
                self.toast(if on { "Line times on" } else { "Line times off" });
                self.request_redraw();
            }
            Action::ToggleHorizontalScroll => {
                if let Some(p) = self.panes.get_mut(&focus) {
                    p.hscroll = !p.hscroll;
                    p.hoff = 0;
                    let on = p.hscroll;
                    self.toast(if on { "No-wrap view on: Shift+wheel or Alt+Shift+arrows scroll sideways" } else { "No-wrap view off" });
                }
            }
            Action::ScrollLeft => self.hscroll_by(focus, -(self.hscroll_step(focus))),
            Action::ScrollRight => self.hscroll_by(focus, self.hscroll_step(focus)),
            Action::ContextMenu => {
                let at = self.pane_boxes.get(&focus).map(|(_, content)| (content.x + 24, content.y + 24)).unwrap_or((24, 24));
                self.context_menu(at.0, at.1);
            }
            Action::ToggleScrollbar => {
                use termira_config::ScrollbarMode as M;
                self.scrollbar_forced = Some(match self.scrollbar_mode(focus) {
                    M::Auto => M::Always,
                    M::Always => M::Never,
                    M::Never => M::Auto,
                });
                self.request_redraw();
            }
            Action::RenameWindow => {
                let cur = self.window_title.clone().unwrap_or_default();
                self.overlay = Overlay::Prompt { label: "Window title (empty = automatic)".into(), text: cur, kind: PromptKind::RenameWindow, back: 0 };
            }
            Action::GroupAll => {
                for p in self.panes.values_mut() {
                    p.group = Some("all".into());
                }
            }
            Action::UngroupAll => {
                for p in self.panes.values_mut() {
                    p.group = None;
                }
            }
            Action::GroupTab | Action::UngroupTab => {
                let name = format!("tab{}", self.ws.active + 1);
                for id in self.ws.tab().panes() {
                    if let Some(p) = self.panes.get_mut(&id) {
                        p.group = (a == Action::GroupTab).then(|| name.clone());
                    }
                }
            }
            Action::InsertNumber | Action::InsertPaddedNumber => {
                let n = self.ws.all_panes().iter().position(|i| *i == focus).map_or(1, |i| i + 1);
                let t = if a == Action::InsertNumber { n.to_string() } else { format!("{n:02}") };
                self.send_input(t.as_bytes());
            }
            Action::NextProfile | Action::PrevProfile => {
                let names: Vec<String> = self.cfg.profiles.keys().cloned().collect();
                if let Some(p) = self.panes.get_mut(&focus) {
                    let i = names.iter().position(|n| *n == p.profile).unwrap_or(0);
                    let j = if a == Action::NextProfile { (i + 1) % names.len() } else { (i + names.len() - 1) % names.len() };
                    p.profile = names[j].clone();
                    let t = format!("Profile: {}", names[j]);
                    self.refresh_theme();
                    self.apply_font();
                    self.toast(t);
                }
            }
            Action::Help => self.open_help(),
            Action::LastTab => {
                if let Some(t) = self.last_tab.filter(|t| *t < self.ws.tabs.len()) {
                    self.ws.active = t;
                }
            }
            Action::AttachSession => self.open_attach_palette(),
            Action::RespawnPane => self.respawn_pane(focus),
            Action::ClipboardHistory => self.open_clip_history(),
            Action::PaneSelect | Action::PaneSwapSelect => self.open_pane_select(a == Action::PaneSwapSelect),
            Action::TabNavigator => self.open_tab_navigator(),
            Action::Launcher => self.open_launcher(),
            Action::MovePaneToNewTab => self.move_pane_to_new_tab(focus),
            Action::MovePaneToNextWindow => self.move_pane_window_request(focus, true),
            Action::MovePaneToPrevWindow => self.move_pane_window_request(focus, false),
            Action::Quit => self.quit_request(false),
        }
        if let Some(w) = &self.window
            && self.window_title.is_none() {
                w.set_title(&self.compose_title());
            }
        self.layout();
    }

    /// Columns moved by one step of horizontal scrolling: a third of the visible width.
    pub(crate) fn hscroll_step(&self, id: u64) -> i32 {
        let vis = self.pane_boxes.get(&id).zip(self.painter.as_ref()).map_or(80, |((_, c), p)| (c.w / (p.cw as i32).max(1)).max(3));
        (vis / 3).max(1)
    }

    /// Scrolls the no-wrap view of a pane by `delta` columns (negative = left); does nothing in a normal pane.
    pub(crate) fn hscroll_by(&mut self, id: u64, delta: i32) {
        let vis = self.pane_boxes.get(&id).zip(self.painter.as_ref()).map_or(80, |((_, c), p)| (c.w / (p.cw as i32).max(1)).max(1));
        let Some(p) = self.panes.get_mut(&id) else { return };
        if !p.hscroll {
            return;
        }
        let max = (i32::from(p.cols) - vis).max(0);
        p.hoff = (i32::from(p.hoff) + delta).clamp(0, max) as u16;
        self.request_redraw();
    }

    pub(super) fn scroll(&mut self, id: u64, s: termira_term::grid::Scroll) {
        if let Some(p) = self.panes.get(&id) {
            p.session.term().scroll_display(s);
        }
        self.request_redraw();
    }

    pub(super) fn jump_prompt(&mut self, id: u64, next: bool) {
        let Some(p) = self.panes.get(&id) else { return };
        let prompts = p.session.prompt_lines();
        if prompts.is_empty() {
            self.toast("No prompt marks: enable the shell integration (termira shell-integration bash|zsh|fish)");
            return;
        }
        let off = p.session.term().grid().display_offset() as i32;
        let top = -off; // grid line shown at the top
        let target = if next { prompts.iter().find(|l| l.0 > top) } else { prompts.iter().rev().find(|l| l.0 < top) };
        match target {
            Some(l) => p.session.scroll_to_line(*l),
            None if next => p.session.term().scroll_display(termira_term::grid::Scroll::Bottom),
            None => {}
        }
        self.request_redraw();
    }
}
