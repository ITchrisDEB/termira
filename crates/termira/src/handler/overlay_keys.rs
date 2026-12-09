//! Keyboard for overlays (menu, palette, prompt, confirmation, hints) and the search bar.


use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::app::{App, GsKey};
use crate::ui::{self, Overlay, Pending, PromptKind};

impl App {
    pub(super) fn overlay_key(&mut self, ev: &KeyEvent) -> bool {
        let r = self.overlay_key_inner(ev);
        self.settings_return();
        r
    }

    /// A list or prompt opened from the settings window has closed: the window comes back.
    pub(crate) fn settings_return(&mut self) {
        if self.settings_saved.is_some() && matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            let status = match &self.overlay {
                Overlay::Message { text, .. } => text.clone(),
                _ => String::new(),
            };
            self.settings_show(status);
        }
    }

    /// Editing key of a one-line field: cursor keys, Ctrl+U / Ctrl+K / Ctrl+W, paste (Ctrl+V, Ctrl+Shift+V, Shift+Insert,
    /// Cmd+V on macOS), or typed text.
    pub(crate) fn field_op(&mut self, ev: &KeyEvent, named: Option<NamedKey>) -> Option<ui::FieldEdit> {
        use ui::FieldEdit as E;
        let ctrl = self.mods.control_key();
        let letter = match ev.key_without_modifiers() {
            Key::Character(s) => s.to_lowercase().chars().next(),
            _ => None,
        };
        let paste = (named == Some(NamedKey::Insert) && self.mods.shift_key())
            || ((ctrl || (cfg!(target_os = "macos") && self.mods.super_key())) && letter == Some('v'));
        if paste {
            return Some(E::Insert(self.clip.get(false)));
        }
        Some(match named {
            Some(NamedKey::Backspace) if ctrl => E::KillWord,
            Some(NamedKey::Backspace) => E::Backspace,
            Some(NamedKey::Delete) => E::Delete,
            Some(NamedKey::ArrowLeft) => E::Left,
            Some(NamedKey::ArrowRight) => E::Right,
            Some(NamedKey::Home) => E::Home,
            Some(NamedKey::End) => E::End,
            _ if ctrl && letter == Some('u') => E::KillToStart,
            _ if ctrl && letter == Some('k') => E::KillToEnd,
            _ if ctrl && letter == Some('w') => E::KillWord,
            _ if ctrl && letter == Some('a') => E::Home,
            _ if ctrl && letter == Some('e') => E::End,
            _ => E::Insert(self.typed_text(ev)?),
        })
    }

    fn overlay_key_inner(&mut self, ev: &KeyEvent) -> bool {
        let named = match &ev.logical_key {
            Key::Named(n) => Some(*n),
            _ => None,
        };
        let text = self.typed_text(ev);
        let ov = std::mem::replace(&mut self.overlay, Overlay::None);
        match ov {
            Overlay::None => true,
            Overlay::Message { .. } => false,
            Overlay::Menu { items, mut sel, x, y, mut open, mut sub_sel } => {
                let key = match named {
                    Some(NamedKey::Escape) => Some(ui::MenuKey::Escape),
                    Some(NamedKey::Enter) => Some(ui::MenuKey::Enter),
                    Some(NamedKey::ArrowDown) => Some(ui::MenuKey::Down),
                    Some(NamedKey::ArrowUp) => Some(ui::MenuKey::Up),
                    Some(NamedKey::ArrowRight) => Some(ui::MenuKey::Right),
                    Some(NamedKey::ArrowLeft) => Some(ui::MenuKey::Left),
                    _ => None,
                };
                let out = key.map_or(ui::MenuOutcome::Keep, |k| ui::menu_key(&items, &mut sel, &mut open, &mut sub_sel, k));
                match out {
                    ui::MenuOutcome::Keep => self.overlay = Overlay::Menu { items, sel, x, y, open, sub_sel },
                    ui::MenuOutcome::Close => {}
                    ui::MenuOutcome::Run(c) => self.run_cmd(c),
                }
                true
            }
            Overlay::Palette { title, mut query, mut items, mut filtered, mut sel } => {
                let mut keep = true;
                let mut run = None;
                match named {
                    Some(NamedKey::Escape) => keep = false,
                    Some(NamedKey::Enter) => {
                        if let Some(i) = filtered.get(sel) {
                            run = items[*i].cmd.clone();
                        }
                        keep = false;
                    }
                    Some(NamedKey::ArrowDown) => sel = (sel + 1).min(filtered.len().saturating_sub(1)),
                    Some(NamedKey::ArrowUp) => sel = sel.saturating_sub(1),
                    Some(NamedKey::Backspace) => {
                        query.pop();
                    }
                    _ => {
                        if let Some(t) = text {
                            query.push_str(&t);
                        }
                    }
                }
                if keep {
                    filtered = ui::palette_filter(&query, &mut items);
                    sel = sel.min(filtered.len().saturating_sub(1));
                    self.overlay = Overlay::Palette { title, query, items, filtered, sel };
                }
                if let Some(c) = run {
                    self.run_cmd(c);
                }
                true
            }
            Overlay::Prompt { label, mut text, kind, mut back } => {
                let edit = match named {
                    Some(NamedKey::Escape) => {
                        match kind {
                            PromptKind::Pref => self.pref_cancel(),
                            PromptKind::Shortcut if self.settings_saved.is_some() => self.settings_show(String::new()),
                            PromptKind::Shortcut => self.shortcuts_open(),
                            _ => {}
                        }
                        return true;
                    }
                    Some(NamedKey::Enter) => {
                        self.apply_prompt(kind, text);
                        return true;
                    }
                    _ => self.field_op(ev, named),
                };
                let changed = edit.is_some_and(|op| ui::field_edit(&mut text, &mut back, op));
                if changed && kind == PromptKind::Pref {
                    self.pref_preview(&text);
                }
                self.overlay = Overlay::Prompt { label, text, kind, back };
                true
            }
            Overlay::Confirm { message, then } => {
                let yes = matches!(named, Some(NamedKey::Enter)) || text.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("y"));
                let no = matches!(named, Some(NamedKey::Escape)) || text.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("n"));
                if yes {
                    match then {
                        Pending::ClosePane(id) => self.close_pane_request(id, true),
                        Pending::CloseTab(i) => self.close_tab_request(i, true),
                        Pending::Quit => self.quit_request(true),
                        Pending::Paste(t) => self.paste_text(t, true),
                        Pending::TriggerSend(id, t) => self.trigger_send(id, &t),
                        Pending::SendToAgent(id, t) => self.send_to_agent_confirmed(id, &t),
                        Pending::DeleteProfile(n) => self.pref_delete_profile_confirmed(&n),
                        Pending::FileTransfer(id) => self.file_transfer_answer(id, true),
                        Pending::WorktreeCreate(repo, task) => self.worktree_create(&repo, &task),
                        Pending::WorktreeRemove(repo, task) => self.worktree_remove(&repo, &task),
                        Pending::AskAssistant(id, ctx) => self.assistant_send(id, &ctx),
                        Pending::ShareJoin(hub, req) => self.share_answer(hub, req, true),
                    }
                } else if !no {
                    self.overlay = Overlay::Confirm { message, then };
                } else if let Pending::FileTransfer(id) = then {
                    self.file_transfer_answer(id, false);
                } else if let Pending::ShareJoin(hub, req) = then {
                    self.share_answer(hub, req, false);
                }
                true
            }
            Overlay::Settings(mut st) => {
                // The search field edits like a prompt for what matters there: paste, and Ctrl+U to empty it.
                let (named, text) = match self.field_op(ev, named) {
                    Some(ui::FieldEdit::Insert(s)) => (named.filter(|n| *n != NamedKey::Insert), Some(s.replace(['\n', '\r', '\t'], " "))),
                    Some(ui::FieldEdit::KillToStart) => {
                        st.query.clear();
                        st.sel = 0;
                        st.scroll = 0;
                        (None, None)
                    }
                    _ => (named, text),
                };
                self.settings_key(st, named, text);
                true
            }
            Overlay::Answer { title, lines, mut scroll } => {
                let page = 10;
                let max = lines.len().saturating_sub(1);
                match named {
                    Some(NamedKey::Escape | NamedKey::Enter) => return true,
                    Some(NamedKey::ArrowDown) => scroll = (scroll + 1).min(max),
                    Some(NamedKey::ArrowUp) => scroll = scroll.saturating_sub(1),
                    Some(NamedKey::PageDown) => scroll = (scroll + page).min(max),
                    Some(NamedKey::PageUp) => scroll = scroll.saturating_sub(page),
                    _ if text.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("q")) => return true,
                    _ => {}
                }
                self.overlay = Overlay::Answer { title, lines, scroll };
                true
            }
            Overlay::GlobalSearch(st) => {
                let alt = self.mods.alt_key();
                let letter = ev.key_without_modifiers().to_text().map(|t| t.to_lowercase());
                let key = match named {
                    Some(NamedKey::Escape) => Some(GsKey::Escape),
                    Some(NamedKey::Enter) => Some(GsKey::Enter),
                    Some(NamedKey::ArrowDown) => Some(GsKey::Down),
                    Some(NamedKey::ArrowUp) => Some(GsKey::Up),
                    Some(NamedKey::PageDown) => Some(GsKey::PageDown),
                    Some(NamedKey::PageUp) => Some(GsKey::PageUp),
                    Some(NamedKey::Backspace) => Some(GsKey::Backspace),
                    _ if alt && letter.as_deref() == Some("c") => Some(GsKey::ToggleCase),
                    _ if alt && letter.as_deref() == Some("r") => Some(GsKey::ToggleRegex),
                    _ if alt => None,
                    _ => text.map(GsKey::Text),
                };
                match key {
                    Some(k) => self.global_search_input(st, k),
                    None => self.overlay = Overlay::GlobalSearch(st),
                }
                true
            }
            Overlay::Replay(mut st) => {
                let key = match named {
                    Some(NamedKey::ArrowLeft) => "left",
                    Some(NamedKey::ArrowRight) => "right",
                    Some(NamedKey::ArrowUp) => "up",
                    Some(NamedKey::ArrowDown) => "down",
                    Some(NamedKey::PageUp) => "pageup",
                    Some(NamedKey::PageDown) => "pagedown",
                    Some(NamedKey::Home) => "home",
                    Some(NamedKey::End) => "end",
                    Some(NamedKey::Enter) => "enter",
                    Some(NamedKey::Escape) => "escape",
                    _ => "",
                };
                if self.replay_key(&mut st, key) {
                    self.overlay = Overlay::Replay(st);
                }
                self.request_redraw();
                true
            }
            Overlay::PaneSelect { labels, mut typed, swap } => {
                if matches!(named, Some(NamedKey::Escape)) {
                    return true;
                }
                if let Some(t) = text {
                    typed.push_str(&t.to_lowercase());
                    if let Some((_, id)) = labels.iter().find(|(l, _)| *l == typed) {
                        let id = *id;
                        if swap {
                            if let Some(f) = self.focused_id() {
                                self.ws.tab_mut().swap(f, id);
                            }
                        } else {
                            self.focus_pane(id);
                        }
                        self.layout();
                        return true;
                    }
                    if labels.iter().any(|(l, _)| l.starts_with(typed.as_str())) {
                        self.overlay = Overlay::PaneSelect { labels, typed, swap };
                    }
                } else {
                    self.overlay = Overlay::PaneSelect { labels, typed, swap };
                }
                true
            }
            Overlay::Hints { hints, mut typed } => {
                if matches!(named, Some(NamedKey::Escape)) {
                    return true;
                }
                if let Some(t) = text {
                    let copy = t.chars().any(|c| c.is_uppercase());
                    typed.push_str(&t.to_lowercase());
                    if let Some((_, h)) = hints.iter().find(|(l, _)| *l == typed) {
                        let h = h.clone();
                        self.activate_hint(&h, copy);
                        return true;
                    }
                    if hints.iter().any(|(l, _)| l.starts_with(typed.as_str())) {
                        self.overlay = Overlay::Hints { hints, typed };
                    }
                } else {
                    self.overlay = Overlay::Hints { hints, typed };
                }
                true
            }
        }
    }

    pub(super) fn apply_prompt(&mut self, kind: PromptKind, text: String) {
        let t = Some(text.clone()).filter(|s| !s.is_empty());
        let Some(f) = self.focused_id() else { return };
        match kind {
            PromptKind::RenamePane => {
                if let Some(p) = self.panes.get_mut(&f) {
                    p.custom_title = t;
                }
            }
            PromptKind::GroupPane => {
                self.set_focused_group(t.map(|g| g.trim().to_string()).filter(|g| !g.is_empty()));
                return;
            }
            PromptKind::NewTheme => {
                self.pref_create_theme(&text);
                return;
            }
            PromptKind::NewProfile => {
                self.pref_create_profile(&text);
                return;
            }
            PromptKind::Shortcut => {
                self.shortcut_apply(&text);
                return;
            }
            PromptKind::SaveLayout => {
                self.layout_save(text.trim());
                return;
            }
            PromptKind::Worktree => {
                self.worktree_confirm(text.trim());
                return;
            }
            PromptKind::Tmux => {
                if let Err(e) = self.tmux_attach(text.trim()) {
                    self.toast(e);
                }
                return;
            }
            PromptKind::Pref => {
                self.pref_apply(&text);
                return;
            }
            PromptKind::BlockLabel | PromptKind::BlockNote => {
                self.block_prompt_apply(f, kind, &text);
                return;
            }
            PromptKind::RenameTab => self.ws.tab_mut().title = t,
            PromptKind::RenameWindow => {
                self.window_title = t;
                if let Some(w) = &self.window {
                    let title = self.window_title.clone().unwrap_or_else(|| self.compose_title());
                    w.set_title(&title);
                }
            }
        }
        self.after_structure_change();
    }

    pub(super) fn search_key(&mut self, id: u64, ev: &KeyEvent) -> bool {
        let named = match &ev.logical_key {
            Key::Named(n) => Some(*n),
            _ => None,
        };
        let shift = self.mods.shift_key();
        match named {
            Some(NamedKey::Escape) => {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.search = None;
                }
                return true;
            }
            Some(NamedKey::Enter) => {
                self.search_step(id, !shift);
                return true;
            }
            Some(NamedKey::Backspace) => {
                if let Some(s) = self.panes.get_mut(&id).and_then(|p| p.search.as_mut()) {
                    s.query.pop();
                }
                self.search_update(id);
                return true;
            }
            _ => {}
        }
        if self.mods.alt_key()
            && let Key::Character(c) = ev.key_without_modifiers() {
                let toggled = match c.as_str() {
                    "c" => {
                        if let Some(s) = self.panes.get_mut(&id).and_then(|p| p.search.as_mut()) {
                            s.opts.case_sensitive = !s.opts.case_sensitive;
                        }
                        true
                    }
                    "r" => {
                        if let Some(s) = self.panes.get_mut(&id).and_then(|p| p.search.as_mut()) {
                            s.opts.regex = !s.opts.regex;
                        }
                        true
                    }
                    _ => false,
                };
                if toggled {
                    self.search_update(id);
                    return true;
                }
            }
        if let Some(t) = self.typed_text(ev) {
            if let Some(s) = self.panes.get_mut(&id).and_then(|p| p.search.as_mut()) {
                s.query.push_str(&t);
            }
            self.search_update(id);
            return true;
        }
        false
    }
}
