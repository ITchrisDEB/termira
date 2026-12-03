//! Preferences: every setting in the schema (`termira_config::schema`), searchable as you type, with the current
//! value, the default value and the help. Choosing a setting opens a prompt; Enter writes to the file
//! while keeping comments (`termira_config::edit_file`) and reloads the configuration, so the theme, the font
//! or the cursor change immediately; an empty prompt restores the default (the key leaves the file).
//! Only simple keys are offered; tables (profiles, themes, layouts, keys) are edited in the file.

use termira_config::schema::{self, Category, Key, Kind};

use super::App;
use crate::ui::{Cmd, Item, Overlay, PromptKind};

/// Keys editable here: no wildcard, no list of tables, no free subtree, no meta level.
fn editable(k: &Key) -> bool {
    !k.path.contains('*') && !k.path.contains("[]") && k.kind != Kind::Any && k.category != Category::Meta
}

impl App {
    fn effective(&self, key: &str) -> Option<termira_toml::Value> {
        termira_toml::parse(&self.cfg.to_toml()).ok()?.get_path(key).cloned()
    }

    fn file_has(&self, key: &str) -> bool {
        std::fs::read_to_string(&self.cfg_path).ok().and_then(|t| termira_toml::Document::parse(&t).ok()).is_some_and(|d| d.contains(key))
    }

    /// Action `preferences`.
    pub(crate) fn preferences_open(&mut self) {
        self.preferences_show(String::new());
    }

    fn preferences_show(&mut self, status: String) {
        if !matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            return;
        }
        let mut items: Vec<Item> = Vec::new();
        for (cat, keys) in schema::by_category() {
            let keys: Vec<&Key> = keys.into_iter().filter(|k| editable(k)).collect();
            if keys.is_empty() {
                continue;
            }
            items.push(Item::separator());
            items.push(Item::heading(cat.title()));
            for k in keys {
                let now = self.effective(k.path).map(|v| termira_toml::inline_value(&v)).unwrap_or_else(|| "(unset)".into());
                let modified = self.file_has(k.path);
                let now: String = now.chars().take(40).collect();
                let label = format!("{} {} = {now}", if modified { "●" } else { " " }, k.path);
                // Short: the list shows the hint on the right, the full description is in the prompt.
                let def: String = k.default.display().chars().take(24).collect();
                let hint = format!("default {def}");
                items.push(Item::new(label, hint, Cmd::EditPref(k.path.to_string())));
            }
        }
        self.pref_table_items(&mut items);
        let filtered: Vec<usize> = (0..items.len()).collect();
        let first = filtered.iter().position(|i| items[*i].cmd.is_some()).unwrap_or(0);
        let head = if status.is_empty() { "Preferences".to_string() } else { format!("Preferences — {status}") };
        self.overlay = Overlay::Palette { title: format!("{head} (● = set in the file, type to search, Enter to edit)"), query: String::new(), items, filtered, sel: first };
        self.request_redraw();
    }

    /// Opens the prompt for a setting.
    pub(crate) fn pref_edit(&mut self, key: String) {
        let key = key.as_str();
        let Some(k) = schema::find(key) else { return };
        let now = self.effective(key).map(|v| termira_toml::inline_value(&v)).unwrap_or_default();
        let range = match (k.min, k.max) {
            (Some(a), Some(b)) => format!(", {a}..{b}"),
            _ => String::new(),
        };
        self.pref_key = Some(key.to_string());
        // Copy of the configuration: the preview changes it live, Escape restores it.
        self.pref_backup = Some(self.cfg.clone());
        self.overlay = Overlay::Prompt { label: format!("{key} ({}{range}) — {} · empty = default", k.kind.name(), k.description), text: now, kind: PromptKind::Pref };
        self.request_redraw();
    }

    /// Answer to the prompt: writes (or restores the default), reloads, then reopens the list.
    pub(crate) fn pref_apply(&mut self, text: &str) {
        let Some(key) = self.pref_key.take() else { return };
        // The preview was not written: start again from the original configuration before saving.
        if let Some(c) = self.pref_backup.take() {
            self.cfg = c;
        }
        let result = if text.trim().is_empty() {
            termira_config::edit_file::reset_key(&self.cfg_path, &key).map(|_| "reset to the default")
        } else {
            termira_config::edit_file::set_key(&self.cfg_path, &key, text).map(|_| "saved")
        };
        match result {
            Ok(what) => {
                self.reload_config(false);
                self.preferences_show(format!("{key}: {what}"));
            }
            Err(e) => self.preferences_show(format!("{key}: {}", e.lines().next().unwrap_or("invalid value"))),
        }
    }

    /// Live preview: the entered value is applied to the in-memory configuration (nothing is written); an invalid
    /// value leaves the previous preview. Escape restores the configuration from before (`pref_cancel`).
    pub(crate) fn pref_preview(&mut self, text: &str) {
        let (Some(key), Some(base)) = (self.pref_key.clone(), self.pref_backup.as_ref()) else { return };
        if text.trim().is_empty() {
            return;
        }
        if let Ok(c) = termira_config::edit_file::preview(base, &key, text) {
            self.cfg = c;
            self.refresh_theme();
            self.apply_font();
            self.request_redraw();
        }
    }

    /// Escape during a setting prompt: the configuration from before the preview comes back.
    pub(crate) fn pref_cancel(&mut self) {
        if let Some(c) = self.pref_backup.take() {
            self.cfg = c;
            self.refresh_theme();
            self.apply_font();
        }
        self.pref_key = None;
        self.preferences_show(String::new());
    }

    /// Profiles and themes: each profile and each theme of the configuration with its settings, plus creating and deleting profiles.
    fn pref_table_items(&self, items: &mut Vec<Item>) {
        let concrete = |pattern: &str, name: &str| pattern.replacen('*', name, 1);
        let section = |title: &str, items: &mut Vec<Item>| {
            items.push(Item::separator());
            items.push(Item::heading(title));
        };
        section("Profiles", items);
        items.push(Item::new("+ New profile…", "inherits the default profile", Cmd::NewProfile));
        let mut names: Vec<&String> = self.cfg.profiles.keys().collect();
        names.sort();
        for name in names {
            if *name != self.cfg.default_profile {
                items.push(Item::new(format!("− Delete profile {name}"), "removes it from the file", Cmd::DeleteProfile(name.clone())));
            }
            for k in schema::KEYS.iter().filter(|k| k.path.starts_with("profiles.*.") && k.path.matches('*').count() == 1 && k.kind != Kind::Any) {
                let path = concrete(k.path, name);
                let now = self.effective(&path).map(|v| termira_toml::inline_value(&v)).unwrap_or_else(|| "(unset)".into());
                let now: String = now.chars().take(36).collect();
                let label = format!("{} {path} = {now}", if self.file_has(&path) { "●" } else { " " });
                items.push(Item::new(label, format!("default {}", k.default.display().chars().take(20).collect::<String>()), Cmd::EditPref(path)));
            }
        }
        section("Custom themes", items);
        items.push(Item::new("+ New theme…", "copy of the active theme, then edit its colours", Cmd::NewTheme));
        if !self.cfg.themes.is_empty() {
            let mut names: Vec<&String> = self.cfg.themes.keys().collect();
            names.sort();
            for name in names {
                for k in schema::KEYS.iter().filter(|k| k.path.starts_with("themes.*.") && k.path.matches('*').count() == 1 && k.kind != Kind::Any) {
                    let path = concrete(k.path, name);
                    let now = self.effective(&path).map(|v| termira_toml::inline_value(&v)).unwrap_or_else(|| "(unset)".into());
                    let now: String = now.chars().take(36).collect();
                    let label = format!("{} {path} = {now}", if self.file_has(&path) { "●" } else { " " });
                    items.push(Item::new(label, if k.required { "required" } else { "optional" }, Cmd::EditPref(path)));
                }
            }
        }
    }

    /// `+ New profile…`: asks for the name.
    pub(crate) fn pref_new_profile(&mut self) {
        self.overlay = Overlay::Prompt { label: "New profile name (letters, digits, - and _) — it inherits the default profile".into(), text: String::new(), kind: PromptKind::NewProfile };
        self.request_redraw();
    }

    /// Creates `[profiles.NAME]` with `extends = "default"`; the profile appears in the list at once so it can be adjusted.
    pub(crate) fn pref_create_profile(&mut self, name: &str) {
        let name = name.trim();
        let ok = !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !ok {
            return self.preferences_show("profile name: letters, digits, - and _ only".into());
        }
        if self.cfg.profiles.contains_key(name) {
            return self.preferences_show(format!("profile {name} already exists"));
        }
        let default = self.cfg.default_profile.clone();
        match termira_config::edit_file::set_key(&self.cfg_path, &format!("profiles.{name}.extends"), &format!("{default:?}")) {
            Ok(()) => {
                self.reload_config(false);
                self.preferences_show(format!("profile {name} created"));
            }
            Err(e) => self.preferences_show(e.lines().next().unwrap_or("could not create").to_string()),
        }
    }

    /// `+ New theme…`: asks for the name.
    pub(crate) fn pref_new_theme(&mut self) {
        self.overlay = Overlay::Prompt { label: "New theme name (letters, digits, - and _) — a copy of the active theme".into(), text: String::new(), kind: PromptKind::NewTheme };
        self.request_redraw();
    }

    /// Creates `[themes.NAME]` with the colours of the active theme (every required key at once); it appears at once so it can be edited.
    pub(crate) fn pref_create_theme(&mut self, name: &str) {
        let name = name.trim();
        let ok = !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !ok {
            return self.preferences_show("theme name: letters, digits, - and _ only".into());
        }
        if self.cfg.themes.contains_key(name) || termira_config::theme::builtin(name).is_some() {
            return self.preferences_show(format!("theme {name} already exists"));
        }
        let t = self.current_theme();
        let q = |c: &termira_config::theme::Rgb| format!("{:?}", c.hex());
        let palette = t.palette.iter().map(q).collect::<Vec<_>>().join(", ");
        let mut pairs: Vec<(String, String)> = vec![
            (format!("themes.{name}.foreground"), q(&t.foreground)),
            (format!("themes.{name}.background"), q(&t.background)),
            (format!("themes.{name}.cursor"), q(&t.cursor)),
            (format!("themes.{name}.selection_bg"), q(&t.selection_bg)),
            (format!("themes.{name}.palette"), format!("[{palette}]")),
        ];
        if let Some(fg) = &t.selection_fg {
            pairs.push((format!("themes.{name}.selection_fg"), q(fg)));
        }
        match termira_config::edit_file::set_keys(&self.cfg_path, &pairs) {
            Ok(()) => {
                self.reload_config(false);
                self.preferences_show(format!("theme {name} created: edit its colours below, then pick it with appearance.dark_theme"));
            }
            Err(e) => self.preferences_show(e.lines().next().unwrap_or("could not create").to_string()),
        }
    }

    /// `− Delete profile`: confirmation.
    pub(crate) fn pref_delete_profile(&mut self, name: String) {
        self.overlay = Overlay::Confirm { message: format!("Delete profile `{name}` from the configuration file?"), then: crate::ui::Pending::DeleteProfile(name) };
        self.request_redraw();
    }

    pub(crate) fn pref_delete_profile_confirmed(&mut self, name: &str) {
        match termira_config::edit_file::reset_key(&self.cfg_path, &format!("profiles.{name}")) {
            Ok(true) => {
                self.reload_config(false);
                self.preferences_show(format!("profile {name} deleted"));
            }
            Ok(false) => self.preferences_show(format!("profile {name} is not in the main file (drop-in file: delete it there)")),
            Err(e) => self.preferences_show(e.lines().next().unwrap_or("could not delete").to_string()),
        }
    }
}
