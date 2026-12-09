//! Shortcut editor: each action with its current keys, search as you type; Enter opens the key prompt
//! (separated by commas). A key already taken by another action is refused by naming it (**conflict detection**);
//! `-` disables the action, an empty prompt restores the default keys. Writing goes through `edit_file`: comments kept.

use termira_config::keys::{Action, Chord};

use super::App;
use crate::ui::{Cmd, Item, Overlay, PromptKind};

impl App {
    /// Action `keys-editor`.
    pub(crate) fn shortcuts_open(&mut self) {
        if !matches!(self.overlay, Overlay::None | Overlay::Message { .. } | Overlay::Prompt { .. }) {
            return;
        }
        let items: Vec<Item> = Action::ALL
            .iter()
            .map(|a| {
                let chords = self.keymap.chords_for(*a);
                let hint = if chords.is_empty() { "(none)".to_string() } else { chords.join(", ") };
                Item::new(a.name(), hint, Cmd::EditShortcut(*a))
            })
            .collect();
        let filtered: Vec<usize> = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Shortcuts (type to search, Enter to edit)".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    fn shortcut_prompt(&mut self, a: Action, note: &str, text: String) {
        self.shortcut_action = Some(a);
        let label = format!("{} — keys separated by commas, `-` = none, empty = default{note}", a.name());
        self.overlay = Overlay::Prompt { label, text, kind: PromptKind::Shortcut, back: 0 };
        self.request_redraw();
    }

    pub(crate) fn shortcut_edit(&mut self, a: Action) {
        let cur = self.keymap.chords_for(a).join(", ");
        self.shortcut_prompt(a, "", cur);
    }

    /// Answer to the prompt: validates the keys, refuses a conflict, writes, reloads, reopens the list.
    pub(crate) fn shortcut_apply(&mut self, text: &str) {
        let Some(a) = self.shortcut_action.take() else { return };
        let path = self.cfg_path.clone();
        let key = format!("keybindings.{}", a.name());
        let t = text.trim();
        if t.is_empty() {
            let r = termira_config::edit_file::reset_key(&path, &key);
            return self.shortcut_done(a, r.map(|_| ()));
        }
        let mut chords: Vec<String> = Vec::new();
        if t != "-" {
            for part in t.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                let chord = match Chord::parse(part) {
                    Ok(c) => c,
                    Err(e) => return self.shortcut_prompt(a, &format!(" — {e}"), text.to_string()),
                };
                if let Some(other) = self.keymap.lookup(&chord).filter(|o| *o != a) {
                    return self.shortcut_prompt(a, &format!(" — CONFLICT: {chord} is already used by {} (unbind it first with `-`)", other.name()), text.to_string());
                }
                chords.push(chord.to_string());
            }
        }
        let list = format!("[{}]", chords.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(", "));
        let r = termira_config::edit_file::set_key(&path, &key, &list);
        self.shortcut_done(a, r);
    }

    fn shortcut_done(&mut self, a: Action, r: Result<(), String>) {
        match r {
            Ok(()) => {
                self.reload_config(false);
                if self.settings_saved.is_some() {
                    self.settings_show(format!("{}: keys saved", a.name()));
                } else {
                    self.shortcuts_open();
                }
            }
            Err(e) => self.shortcut_prompt(a, &format!(" — {}", e.lines().next().unwrap_or("invalid")), String::new()),
        }
    }
}
