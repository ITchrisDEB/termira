//! Preferences: every setting in the schema (`termira_config::schema`), searchable as you type, with the current
//! value, the default value and the help. Choosing a setting opens a prompt; Enter writes to the file
//! while keeping comments (`termira_config::edit_file`) and reloads the configuration, so the theme, the font
//! or the cursor change immediately; an empty prompt restores the default (the key leaves the file).
//! Only simple keys are offered; tables (profiles, themes, layouts, keys) are edited in the file.

use termira_config::schema;

use super::App;
use crate::ui::{Overlay, PromptKind};

/// Settings whose value is one string (text, colour, name from a list): their field shows and takes the bare text, the
/// TOML quotes are added when it is written. The other kinds are typed as TOML (`12`, `true`, `["a", "b"]`).
fn bare_string(key: &str) -> bool {
    schema::find(key).is_some_and(|k| matches!(k.kind, schema::Kind::Str | schema::Kind::Enum(_) | schema::Kind::Color))
}

/// TOML text to write for what was typed in the field of `key`.
pub(crate) fn field_to_toml(key: &str, text: &str) -> String {
    if bare_string(key) { termira_toml::inline_value(&termira_toml::Value::String(text.to_string())) } else { text.to_string() }
}

impl App {
    fn effective(&self, key: &str) -> Option<termira_toml::Value> {
        termira_toml::parse(&self.cfg.to_toml()).ok()?.get_path(key).cloned()
    }

    /// Action `preferences`.
    pub(crate) fn preferences_open(&mut self) {
        self.preferences_show(String::new());
    }

    fn preferences_show(&mut self, status: String) {
        self.settings_show(status);
    }

    /// Opens the prompt for a setting.
    pub(crate) fn pref_edit(&mut self, key: String) {
        let key = key.as_str();
        let Some(k) = schema::find(key) else { return };
        let now = match self.effective(key) {
            Some(termira_toml::Value::String(t)) if bare_string(key) => t,
            Some(v) => termira_toml::inline_value(&v),
            None => String::new(),
        };
        let range = match (k.min, k.max) {
            (Some(a), Some(b)) => format!(", {a}..{b}"),
            _ => String::new(),
        };
        self.pref_key = Some(key.to_string());
        // Copy of the configuration: the preview changes it live, Escape restores it.
        self.pref_backup = Some(self.cfg.clone());
        self.overlay = Overlay::Prompt { label: format!("{key} ({}{range}) — {} · empty = default", k.kind.name(), k.description), text: now, kind: PromptKind::Pref, back: 0 };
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
            termira_config::edit_file::reset_setting(&self.cfg_path, &key).map(|_| "reset to the default")
        } else {
            termira_config::edit_file::set_setting(&self.cfg_path, &key, &field_to_toml(&key, text)).map(|_| "saved")
        };
        match result {
            Ok(what) => {
                self.reload_config(false);
                self.preferences_show(format!("{key}: {what}"));
            }
            Err(e) => self.preferences_show(crate::app::settings::error_text(&key, &e)),
        }
    }

    /// Live preview: the entered value is applied to the in-memory configuration (nothing is written); an invalid
    /// value leaves the previous preview. Escape restores the configuration from before (`pref_cancel`).
    pub(crate) fn pref_preview(&mut self, text: &str) {
        let (Some(key), Some(base)) = (self.pref_key.clone(), self.pref_backup.as_ref()) else { return };
        if text.trim().is_empty() {
            return;
        }
        if let Ok(c) = termira_config::edit_file::preview(base, &key, &field_to_toml(&key, text)) {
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

    /// `+ New profile…`: asks for the name.
    pub(crate) fn pref_new_profile(&mut self) {
        self.overlay = Overlay::Prompt { label: "New profile name (letters, digits, - and _) — it inherits the default profile".into(), text: String::new(), kind: PromptKind::NewProfile, back: 0 };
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
                self.settings_goto = Some(format!("Profile: {name}"));
                self.preferences_show(format!("profile {name} created"));
            }
            Err(e) => self.preferences_show(e.lines().next().unwrap_or("could not create").to_string()),
        }
    }

    /// `+ New theme…`: asks for the name.
    pub(crate) fn pref_new_theme(&mut self) {
        self.overlay = Overlay::Prompt { label: "New theme name (letters, digits, - and _) — a copy of the active theme".into(), text: String::new(), kind: PromptKind::NewTheme, back: 0 };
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
                self.settings_goto = Some(format!("Theme: {name}"));
                self.preferences_show(format!("theme {name} created: edit its colours below, then pick it as the dark or light theme of a profile"));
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
