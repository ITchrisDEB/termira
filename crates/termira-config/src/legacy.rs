//! Files written before format version 2: `[appearance]` mixed what belongs to the window with what belongs to a pane, and a
//! profile could force a single `theme` on top of the light/dark pair. Now the window keys live in `[window]` and the pane keys
//! in each profile. Such files still load: [`relocate`] moves the old keys in memory (a value already set at the new place
//! wins), and the version 2 migration rewrites the file the same way.

use termira_toml::{Table, Value};

/// `[appearance]` keys that went to `[window]`: (old name, new name).
pub const WINDOW_KEYS: &[(&str, &str)] = &[
    ("renderer", "renderer"),
    ("gpu", "gpu"),
    ("text_engine", "text_engine"),
    ("tab_bar", "tab_bar"),
    ("pane_titlebars", "pane_titlebars"),
    ("separator_width", "separator_width"),
    ("separator_color", "separator_color"),
    ("blur", "blur"),
    ("borderless", "borderless"),
    ("shader", "shader"),
    ("ui_font_size", "ui_font_size"),
    ("window_width", "width"),
    ("window_height", "height"),
];

/// `[appearance]` keys that went to every profile (same name).
pub const PROFILE_KEYS: &[&str] = &[
    "color_mode",
    "dark_theme",
    "light_theme",
    "padding",
    "scrollbar",
    "block_gutter",
    "block_timestamps",
    "line_timestamps",
    "horizontal_scroll_columns",
    "ruler_column",
    "smooth_scroll",
    "background_image",
    "background_layout",
    "background_opacity",
    "background_tint",
];

/// New place of an old key (`appearance.padding` → `profiles.*.padding`), for messages.
pub fn new_path(old: &str) -> Option<String> {
    if let Some(k) = old.strip_prefix("appearance.") {
        if let Some((_, n)) = WINDOW_KEYS.iter().find(|(o, _)| *o == k) {
            return Some(format!("window.{n}"));
        }
        if PROFILE_KEYS.contains(&k) {
            return Some(format!("profiles.*.{k}"));
        }
    }
    let segs: Vec<&str> = old.split('.').collect();
    (segs.len() == 3 && segs[0] == "profiles" && segs[2] == "theme").then(|| format!("profiles.{}.dark_theme and light_theme", segs[1]))
}

/// Splits an `[appearance]` table into (window keys renamed, profile keys, keys unknown to both).
pub fn split_appearance(a: &Table) -> (Table, Table, Table) {
    let (mut window, mut profile, mut rest) = (Table::new(), Table::new(), Table::new());
    for (k, v) in a {
        if let Some((_, n)) = WINDOW_KEYS.iter().find(|(o, _)| *o == k) {
            window.insert(*n, v.clone());
        } else if PROFILE_KEYS.contains(&k) {
            profile.insert(k, v.clone());
        } else {
            rest.insert(k, v.clone());
        }
    }
    (window, profile, rest)
}

/// A profile's old `theme = X`: both themes become X (keys already present win). Returns whether something changed.
pub fn convert_profile_theme(p: &mut Table) -> bool {
    let Some(t) = p.remove("theme") else { return false };
    for k in ["dark_theme", "light_theme"] {
        if !p.contains_key(k) {
            p.insert(k, t.clone());
        }
    }
    true
}

/// Puts each key of `keys` into `p` where `p` has none. Returns the keys written.
pub fn fill(p: &mut Table, keys: &Table) -> Vec<String> {
    let mut done = Vec::new();
    for (k, v) in keys {
        if !p.contains_key(k) {
            p.insert(k, v.clone());
            done.push(k.to_string());
        }
    }
    done
}

fn table_mut<'a>(root: &'a mut Table, key: &str) -> Option<&'a mut Table> {
    if !root.contains_key(key) {
        root.insert(key, Value::Table(Table::new()));
    }
    match root.get_mut(key) {
        Some(Value::Table(t)) => Some(t),
        _ => None,
    }
}

/// Moves the old keys of a merged configuration table to their new place, in memory. `profiles` must already have its
/// `extends` resolved (the values go into every profile). Returns one note per change.
pub fn relocate(root: &mut Table) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(Value::Table(ps)) = root.get_mut("profiles") {
        let names: Vec<String> = ps.keys().map(str::to_string).collect();
        for n in names {
            if let Some(Value::Table(p)) = ps.get_mut(&n) {
                if convert_profile_theme(p) {
                    notes.push(format!("profiles.{n}.theme → dark_theme and light_theme"));
                }
            }
        }
    }
    let Some(Value::Table(a)) = root.get("appearance") else { return notes };
    let (window, profile, rest) = split_appearance(a);
    if rest.is_empty() {
        root.remove("appearance");
    } else {
        // Unknown keys stay where they were, so the decoder reports them with their path.
        root.insert("appearance", Value::Table(rest));
    }
    if let Some(w) = table_mut(root, "window").filter(|_| !window.is_empty()) {
        for k in fill(w, &window) {
            notes.push(format!("appearance → window.{k}"));
        }
    }
    if let Some(ps) = table_mut(root, "profiles").filter(|_| !profile.is_empty()) {
        if !ps.contains_key("default") {
            ps.insert("default", Value::Table(Table::new()));
        }
        let names: Vec<String> = ps.keys().map(str::to_string).collect();
        for n in names {
            if let Some(Value::Table(p)) = ps.get_mut(&n) {
                for k in fill(p, &profile) {
                    notes.push(format!("appearance.{k} → profiles.{n}.{k}"));
                }
            }
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Table {
        s.parse().unwrap()
    }

    #[test]
    fn old_keys_go_to_the_window_and_every_profile() {
        let mut root = t("[appearance]\nrenderer = \"gpu\"\nwindow_width = 800\npadding = 6.0\ndark_theme = \"nord\"\n[profiles.default]\nfont_size = 12.0\n[profiles.work]\npadding = 1.0\n");
        relocate(&mut root);
        assert!(root.get("appearance").is_none());
        let w = root["window"].as_table().unwrap();
        assert_eq!(w["renderer"].as_str(), Some("gpu"));
        assert_eq!(w["width"].as_integer(), Some(800));
        let ps = root["profiles"].as_table().unwrap();
        assert_eq!(ps["default"]["padding"].as_float(), Some(6.0));
        assert_eq!(ps["default"]["dark_theme"].as_str(), Some("nord"));
        assert_eq!(ps["work"]["padding"].as_float(), Some(1.0), "the profile's own value wins");
        assert_eq!(ps["work"]["dark_theme"].as_str(), Some("nord"));
    }

    #[test]
    fn a_profile_theme_becomes_both_themes() {
        let mut root = t("[profiles.root]\ntheme = \"high-contrast\"\nlight_theme = \"default-light\"\n");
        relocate(&mut root);
        let p = root["profiles"]["root"].as_table().unwrap();
        assert!(p.get("theme").is_none());
        assert_eq!(p["dark_theme"].as_str(), Some("high-contrast"));
        assert_eq!(p["light_theme"].as_str(), Some("default-light"));
    }

    #[test]
    fn unknown_old_keys_stay_for_the_error_message() {
        let mut root = t("[appearance]\npadding = 1.0\npaddng = 2.0\n");
        relocate(&mut root);
        assert_eq!(root["appearance"].as_table().unwrap().len(), 1);
        assert_eq!(new_path("appearance.window_height").as_deref(), Some("window.height"));
        assert_eq!(new_path("appearance.padding").as_deref(), Some("profiles.*.padding"));
        assert_eq!(new_path("appearance.nope"), None);
    }
}
