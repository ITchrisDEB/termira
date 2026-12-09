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

/// Message for a key the schema does not know; an old key says where it went.
pub fn unknown(key: &str) -> String {
    match crate::legacy::new_path(key) {
        Some(n) => format!("`{key}` moved to `{n}` (format version 2)"),
        None => format!("unknown key `{key}` (the keys are listed in docs/config.schema.json)"),
    }
}

/// Write `key = value`. Error (file unchanged) when the key is not in the schema or the result is invalid.
pub fn set_key(path: &Path, key: &str, value_text: &str) -> Result<(), String> {
    if schema::find(key).is_none() {
        return Err(unknown(key));
    }
    let mut doc = open(path)?;
    doc.set(key, parse_value(value_text)).map_err(|e| format!("cannot set `{key}`: {e}"))?;
    check(&doc, path)?;
    write(path, &doc)
}

/// File holding the keys of profile `name`: `profiles/NAME.toml` beside the configuration, when it exists.
pub fn profile_file(config: &Path, name: &str) -> Option<std::path::PathBuf> {
    let f = config.parent()?.join("profiles").join(format!("{name}.toml"));
    f.is_file().then_some(f)
}

/// Where `key` lives: `profiles.NAME.KEY` goes to the profile's own file (as `KEY`) unless the main file already sets it
/// (the main file wins over the profile file, so writing there would change nothing). Other keys: the main file.
pub fn target_of(config: &Path, key: &str) -> (std::path::PathBuf, String) {
    let segs: Vec<&str> = key.splitn(3, '.').collect();
    if let [ "profiles", name, rest ] = segs[..] {
        if let Some(f) = profile_file(config, name) {
            if !open(config).is_ok_and(|d| d.contains(key)) {
                return (f, rest.to_string());
            }
        }
    }
    (config.to_path_buf(), key.to_string())
}

/// Is `key` set in a file (the main one, or the profile's own file)?
pub fn is_set(config: &Path, key: &str) -> bool {
    let (file, k) = target_of(config, key);
    open(&file).is_ok_and(|d| d.contains(&k))
}

/// Writes a profile file: checked as `[profiles.NAME]` against the schema, then the whole configuration is loaded with it;
/// on failure the previous content is put back.
fn write_profile_file(config: &Path, file: &Path, name: &str, doc: &termira_toml::Document) -> Result<(), String> {
    let t = crate::import::parse_table(doc.as_str())?;
    let mut ps = termira_toml::Table::new();
    ps.insert(name.to_string(), termira_toml::Value::Table(t));
    let mut root = termira_toml::Table::new();
    root.insert("profiles", termira_toml::Value::Table(ps));
    let issues = schema::validate_table(&root);
    if !issues.is_empty() {
        return Err(issues.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("\n"));
    }
    let before = std::fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    write(file, doc)?;
    if let Err(e) = Config::load(config) {
        let _ = std::fs::write(file, before);
        return Err(e.to_string());
    }
    Ok(())
}

/// [`set_key`], but a profile key goes to the profile's own file when it has one (see [`target_of`]).
pub fn set_setting(config: &Path, key: &str, value_text: &str) -> Result<(), String> {
    let (file, k) = target_of(config, key);
    if file == config {
        return set_key(config, key, value_text);
    }
    if schema::find(key).is_none() {
        return Err(unknown(key));
    }
    let name = key.split('.').nth(1).unwrap_or_default();
    let mut doc = open(&file)?;
    doc.set(&k, parse_value(value_text)).map_err(|e| format!("cannot set `{key}`: {e}"))?;
    write_profile_file(config, &file, name, &doc)
}

/// [`reset_key`] for a key that may live in a profile's own file.
pub fn reset_setting(config: &Path, key: &str) -> Result<bool, String> {
    let (file, k) = target_of(config, key);
    if file == config {
        return reset_key(config, key);
    }
    let mut doc = open(&file)?;
    if !doc.contains(&k) {
        return Ok(false);
    }
    doc.remove(&k).map_err(|e| format!("cannot remove `{key}`: {e}"))?;
    let name = key.split('.').nth(1).unwrap_or_default();
    write_profile_file(config, &file, name, &doc)?;
    Ok(true)
}

/// Write several keys at once: validation runs once, at the end (needed for a table that is valid only when complete,
/// such as a theme with its required keys). Error (file unchanged) when one of them is unknown or the result is invalid.
pub fn set_keys(path: &Path, pairs: &[(String, String)]) -> Result<(), String> {
    let mut doc = open(path)?;
    for (key, value_text) in pairs {
        if schema::find(key).is_none() {
            return Err(unknown(key));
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
        return Err(unknown(key));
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
    fn profile_keys_go_to_the_profile_file() {
        let f = tmp("dropin");
        let dir = f.parent().unwrap();
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        std::fs::write(&f, "# main\n[window]\nblur = false\n").unwrap();
        std::fs::write(dir.join("profiles/work.toml"), "# work\nfont_size = 12.0\n").unwrap();
        set_setting(&f, "profiles.work.padding", "6.0").unwrap();
        let work = std::fs::read_to_string(dir.join("profiles/work.toml")).unwrap();
        assert!(work.contains("# work") && work.contains("padding = 6.0"), "{work}");
        assert!(!std::fs::read_to_string(&f).unwrap().contains("padding"));
        assert!(is_set(&f, "profiles.work.padding"));
        assert_eq!(Config::load(&f).unwrap().profiles["work"].padding, 6.0);
        assert!(set_setting(&f, "profiles.work.padding", "99999").is_err());
        assert!(std::fs::read_to_string(dir.join("profiles/work.toml")).unwrap().contains("padding = 6.0"), "refused: unchanged");
        assert_eq!(reset_setting(&f, "profiles.work.padding"), Ok(true));
        assert!(!is_set(&f, "profiles.work.padding"));
        // Without its own file, a profile is written in the main file.
        set_setting(&f, "profiles.default.padding", "3.0").unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().contains("padding = 3.0"));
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
        std::fs::write(&f, "# top\n[window]\nseparator_width = 4.0 # margin\n").unwrap();
        set_key(&f, "window.tab_bar", "always").unwrap();
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("# top") && t.contains("# margin") && t.contains("tab_bar = \"always\""), "{t}");
        assert_eq!(reset_key(&f, "window.tab_bar"), Ok(true));
        assert!(!std::fs::read_to_string(&f).unwrap().contains("tab_bar"));
        assert_eq!(reset_key(&f, "window.tab_bar"), Ok(false));
    }

    #[test]
    fn a_whole_theme_can_be_written_at_once_but_not_key_by_key() {
        let f = tmp("theme-copy");
        std::fs::write(&f, "# my settings\n[window]\nseparator_width = 4.0\n").unwrap();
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
        std::fs::write(&f, "[profiles.default]\npadding = 4.0\n").unwrap();
        let before = std::fs::read_to_string(&f).unwrap();
        assert!(set_key(&f, "profiles.default.padding", "99999").is_err());
        assert!(set_key(&f, "window.nope", "1").is_err());
        assert!(set_key(&f, "profiles.default.color_mode", "purple").is_err());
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
        set_key(&f, "profiles.default.dark_theme", "\"nord\"").unwrap();
        set_key(&f, "profiles.default.font_family", "\"DejaVu Sans Mono\"").unwrap();
        set_key(&f, "leader.key", "\"ctrl+b\"").unwrap();
        for (a, k) in [("new-tab", "leader+c"), ("next-tab", "leader+n"), ("prev-tab", "leader+p"), ("close-pane", "leader+x"), ("split-horizontal", "leader+minus"), ("split-vertical", "leader+backslash")] {
            set_key(&f, &format!("keybindings.{a}"), &format!("[\"{k}\"]")).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
        let c = Config::load(&f).expect("valid file");
        assert_eq!(c.profile(Some("default")).dark_theme, "nord");
        assert!(c.keymap().is_ok());
        assert!(std::fs::read_to_string(&f).unwrap().contains('#'), "the template comments are kept");
    }

    #[test]
    fn preview_applies_without_writing_and_refuses_bad_values() {
        let base = Config::default();
        let c = preview(&base, "profiles.default.padding", "9.0").unwrap();
        assert_eq!(c.profiles["default"].padding, 9.0);
        assert_ne!(base.profiles["default"].padding, 9.0, "the base is not modified");
        assert!(preview(&base, "profiles.default.padding", "99999").is_err());
        assert!(preview(&base, "window.nope", "1").is_err());
        assert!(preview(&base, "profiles.default.color_mode", "purple").is_err());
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
        set_key(&f, "profiles.travail.light_theme", "\"nord\"").unwrap();
        let c = Config::load(&f).unwrap();
        assert!(c.profiles.contains_key("travail"));
        assert_eq!(c.profile(Some("travail")).font_size, 14.0);
        assert_eq!(c.profile(Some("travail")).light_theme, "nord");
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
