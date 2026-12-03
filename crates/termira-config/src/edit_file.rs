//! Write a key into the configuration file while keeping comments and formatting. Used by the
//! `config set` command, by `config get` on the read side, and by the preferences window: one logic.
//! Nothing is written when the result is invalid (unknown key, value out of range, structural error).

use std::path::Path;

use crate::{schema, Config};

/// Typed value: TOML (`4.0`, `true`, `["a"]`), otherwise a bare word taken as a string.
pub fn parse_value(text: &str) -> termira_toml::Value {
    let t = text.trim();
    match termira_toml::parse(&format!("v = {t}")) {
        Ok(termira_toml::Value::Table(mut tab)) => tab.remove("v"),
        _ => None,
    }
    .unwrap_or_else(|| termira_toml::Value::String(t.to_string()))
}

/// Validate the result the way a real load will: schema, then a full load (includes, `extends`, files
/// dropped beside it) of a neighbouring copy of the file, deleted immediately.
fn check(doc: &termira_toml::Document, path: &Path) -> Result<(), String> {
    let issues = schema::validate_str(doc.as_str());
    if !issues.is_empty() {
        return Err(issues.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("\n"));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "config.toml".into());
    let candidate = path.with_file_name(format!(".{name}.candidat"));
    if let Some(d) = candidate.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&candidate, doc.as_str()).map_err(|e| format!("cannot write {}: {e}", candidate.display()))?;
    let r = Config::load(&candidate).map(|_| ()).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&candidate);
    r
}

fn write(path: &Path, doc: &termira_toml::Document) -> Result<(), String> {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    // Atomic write: neighbouring file then rename, so a half-written file is never left behind.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.as_str()).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

fn open(path: &Path) -> Result<termira_toml::Document, String> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    termira_toml::Document::parse(&old).map_err(|e| format!("{}: {e}", path.display()))
}

/// Write `key = value`. Error (file unchanged) when the key is not in the schema or the result is invalid.
pub fn set_key(path: &Path, key: &str, value_text: &str) -> Result<(), String> {
    if schema::find(key).is_none() {
        return Err(format!("unknown key `{key}` (the keys are listed in docs/config.schema.json)"));
    }
    let mut doc = open(path)?;
    doc.set(key, parse_value(value_text)).map_err(|e| format!("cannot set `{key}`: {e}"))?;
    check(&doc, path)?;
    write(path, &doc)
}

/// Write several keys at once: validation runs once, at the end (needed for a table that is valid only when complete,
/// such as a theme with its required keys). Error (file unchanged) when one of them is unknown or the result is invalid.
pub fn set_keys(path: &Path, pairs: &[(String, String)]) -> Result<(), String> {
    let mut doc = open(path)?;
    for (key, value_text) in pairs {
        if schema::find(key).is_none() {
            return Err(format!("unknown key `{key}`"));
        }
        doc.set(key, parse_value(value_text)).map_err(|e| format!("cannot set `{key}`: {e}"))?;
    }
    check(&doc, path)?;
    write(path, &doc)
}

/// Configuration obtained by applying `key = value` to `base`, without writing anything: used for the live preferences preview.
/// `Err` when the value is invalid (unknown key, out of range, wrong type…).
pub fn preview(base: &Config, key: &str, value_text: &str) -> Result<Config, String> {
    if schema::find(key).is_none() {
        return Err(format!("unknown key `{key}`"));
    }
    let mut doc = termira_toml::Document::parse(&base.to_toml()).map_err(|e| e.to_string())?;
    doc.set(key, parse_value(value_text)).map_err(|e| e.to_string())?;
    let issues = schema::validate_str(doc.as_str());
    if let Some(i) = issues.first() {
        return Err(i.to_string());
    }
    Config::parse(doc.as_str()).map_err(|e| e.to_string())
}

/// Remove the key from the file: it returns to its default. `Ok(false)` when it was not there.
pub fn reset_key(path: &Path, key: &str) -> Result<bool, String> {
    let mut doc = open(path)?;
    if !doc.contains(key) {
        return Ok(false);
    }
    doc.remove(key).map_err(|e| format!("cannot remove `{key}`: {e}"))?;
    check(&doc, path)?;
    write(path, &doc)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("termira-edit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("c.toml")
    }

    #[test]
    fn values_are_toml_or_bare_words() {
        assert_eq!(parse_value("4.0"), termira_toml::Value::Float(4.0));
        assert_eq!(parse_value(" true "), termira_toml::Value::Boolean(true));
        assert_eq!(parse_value("dark"), termira_toml::Value::String("dark".into()));
        assert_eq!(parse_value("\"a b\""), termira_toml::Value::String("a b".into()));
    }

    #[test]
    fn set_keeps_comments_and_reset_removes_the_key() {
        let f = tmp("set");
        std::fs::write(&f, "# top\n[appearance]\npadding = 4.0 # margin\n").unwrap();
        set_key(&f, "appearance.color_mode", "dark").unwrap();
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("# top") && t.contains("# margin") && t.contains("color_mode = \"dark\""), "{t}");
        assert_eq!(reset_key(&f, "appearance.color_mode"), Ok(true));
        assert!(!std::fs::read_to_string(&f).unwrap().contains("color_mode"));
        assert_eq!(reset_key(&f, "appearance.color_mode"), Ok(false));
    }

    #[test]
    fn a_whole_theme_can_be_written_at_once_but_not_key_by_key() {
        let f = tmp("theme-copy");
        std::fs::write(&f, "# my settings\n[appearance]\npadding = 4.0\n").unwrap();
        let t = crate::theme::builtin("default-dark").unwrap();
        // A single key: the theme is incomplete, so it is refused and the file stays intact.
        assert!(set_key(&f, "themes.copie.foreground", &format!("{:?}", t.foreground.hex())).is_err());
        let pal = t.palette.iter().map(|c| format!("{:?}", c.hex())).collect::<Vec<_>>().join(", ");
        let pairs: Vec<(String, String)> = vec![
            ("themes.copie.foreground".into(), format!("{:?}", t.foreground.hex())),
            ("themes.copie.background".into(), format!("{:?}", t.background.hex())),
            ("themes.copie.cursor".into(), format!("{:?}", t.cursor.hex())),
            ("themes.copie.selection_bg".into(), format!("{:?}", t.selection_bg.hex())),
            ("themes.copie.palette".into(), format!("[{pal}]")),
        ];
        set_keys(&f, &pairs).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("# my settings") && text.contains("[themes.copie]"), "{text}");
        let c = Config::load(&f).unwrap();
        assert_eq!(c.themes["copie"], t, "the copied theme is identical to the original");
        // An unknown key in the batch: nothing is written.
        let before = std::fs::read_to_string(&f).unwrap();
        assert!(set_keys(&f, &[("themes.copie.nope".into(), "1".into())]).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), before);
    }

    #[test]
    fn invalid_writes_leave_the_file_unchanged() {
        let f = tmp("bad");
        std::fs::write(&f, "[appearance]\npadding = 4.0\n").unwrap();
        let before = std::fs::read_to_string(&f).unwrap();
        assert!(set_key(&f, "appearance.padding", "99999").is_err());
        assert!(set_key(&f, "appearance.nope", "1").is_err());
        assert!(set_key(&f, "appearance.color_mode", "purple").is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), before);
        assert!(!f.with_extension("toml.tmp").exists());
    }

    /// Every setting offered by the preferences accepts its own default: the schema and the structures agree.
    #[test]
    fn every_editable_key_accepts_its_default() {
        use crate::schema::{Category, Kind, KEYS};
        let mut tried = 0;
        let mut refused: Vec<String> = Vec::new();
        for k in KEYS.iter().filter(|k| !k.path.contains('*') && !k.path.contains("[]") && k.kind != Kind::Any && k.category != Category::Meta) {
            // `leader.timeout_ms` only makes sense with `leader.key` (required): the only setting that depends on another.
            if k.path == "leader.timeout_ms" {
                continue;
            }
            let Some(v) = k.default.to_value() else { continue };
            let f = tmp(&format!("def-{}", k.path.replace('.', "-")));
            let text = termira_toml::inline_value(&v);
            if let Err(e) = set_key(&f, k.path, &text) {
                refused.push(format!("{} = {text} : {e}", k.path));
            }
            tried += 1;
        }
        assert!(refused.is_empty(), "settings refused: {refused:#?}");
        assert!(tried > 40, "too few keys tried: {tried}");
    }

    /// The first-run assistant's answers produce a valid configuration, commented template included.
    #[test]
    fn first_run_answers_write_a_valid_file() {
        let f = tmp("wizard");
        std::fs::write(&f, crate::EXAMPLE_CONFIG).unwrap();
        set_key(&f, "profiles.default.theme", "\"nord\"").unwrap();
        set_key(&f, "profiles.default.font_family", "\"DejaVu Sans Mono\"").unwrap();
        set_key(&f, "leader.key", "\"ctrl+b\"").unwrap();
        for (a, k) in [("new-tab", "leader+c"), ("next-tab", "leader+n"), ("prev-tab", "leader+p"), ("close-pane", "leader+x"), ("split-horizontal", "leader+minus"), ("split-vertical", "leader+backslash")] {
            set_key(&f, &format!("keybindings.{a}"), &format!("[\"{k}\"]")).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
        let c = Config::load(&f).expect("valid file");
        assert_eq!(c.profile(Some("default")).theme.as_deref(), Some("nord"));
        assert!(c.keymap().is_ok());
        assert!(std::fs::read_to_string(&f).unwrap().contains('#'), "the template comments are kept");
    }

    #[test]
    fn preview_applies_without_writing_and_refuses_bad_values() {
        let base = Config::default();
        let c = preview(&base, "appearance.padding", "9.0").unwrap();
        assert_eq!(c.appearance.padding, 9.0);
        assert_ne!(base.appearance.padding, 9.0, "the base is not modified");
        assert!(preview(&base, "appearance.padding", "99999").is_err());
        assert!(preview(&base, "appearance.nope", "1").is_err());
        assert!(preview(&base, "appearance.color_mode", "purple").is_err());
    }

    /// A shortcut written by the editor is read back by the keyboard; `[]` disables the action.
    #[test]
    fn shortcuts_written_by_the_editor_are_read_back() {
        use crate::keys::{Action, Chord};
        let f = tmp("keys");
        set_key(&f, "keybindings.new-tab", "[\"ctrl+alt+n\"]").unwrap();
        let km = Config::load(&f).unwrap().keymap().unwrap();
        assert_eq!(km.lookup(&Chord::parse("ctrl+alt+n").unwrap()), Some(Action::NewTab));
        set_key(&f, "keybindings.new-tab", "[]").unwrap();
        let km = Config::load(&f).unwrap().keymap().unwrap();
        assert!(km.chords_for(Action::NewTab).is_empty(), "empty list = disabled");
        assert_eq!(reset_key(&f, "keybindings.new-tab"), Ok(true));
        let km = Config::load(&f).unwrap().keymap().unwrap();
        assert!(!km.chords_for(Action::NewTab).is_empty(), "back to the default keys");
    }

    /// Creating, setting, and deleting a profile from the preferences: the file stays valid at each step.
    #[test]
    fn a_profile_can_be_created_tuned_and_deleted() {
        let f = tmp("profile");
        std::fs::write(&f, "# my file\n").unwrap();
        set_key(&f, "profiles.travail.extends", "\"default\"").unwrap();
        set_key(&f, "profiles.travail.font_size", "14.0").unwrap();
        set_key(&f, "profiles.travail.theme", "\"nord\"").unwrap();
        let c = Config::load(&f).unwrap();
        assert!(c.profiles.contains_key("travail"));
        assert_eq!(c.profile(Some("travail")).font_size, 14.0);
        assert_eq!(c.profile(Some("travail")).theme.as_deref(), Some("nord"));
        assert!(set_key(&f, "profiles.travail.font_size", "9999").is_err(), "out of range refused");
        assert_eq!(reset_key(&f, "profiles.travail"), Ok(true));
        let c = Config::load(&f).unwrap();
        assert!(!c.profiles.contains_key("travail"));
        assert!(std::fs::read_to_string(&f).unwrap().contains("# my file"));
    }

    /// The settings of a custom theme are edited one by one.
    #[test]
    fn a_custom_theme_colour_can_be_edited() {
        let f = tmp("theme");
        let palette = (0..16).map(|i| format!("\"#{:02x}{:02x}{:02x}\"", i * 10, i * 10, i * 10)).collect::<Vec<_>>().join(", ");
        std::fs::write(&f, format!("[themes.mien]\nforeground = \"#ffffff\"\nbackground = \"#000000\"\ncursor = \"#ffffff\"\nselection_bg = \"#333333\"\npalette = [{palette}]\n")).unwrap();
        set_key(&f, "themes.mien.background", "\"#101010\"").unwrap();
        assert!(set_key(&f, "themes.mien.cursor", "\"not-a-colour\"").is_err());
        assert!(Config::load(&f).unwrap().themes.contains_key("mien"));
    }
}
