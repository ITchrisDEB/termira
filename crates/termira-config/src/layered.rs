//! Layered configuration: one main file plus optional drop-in files.
//!
//! ```text
//! ~/.config/termira/
//!   config.toml            main file (may list `include = ["extra.toml"]`)
//!   keybindings.toml       merged into [keybindings]
//!   profiles/NAME.toml     the keys of [profiles.NAME] (may say `extends = "other"`)
//!   themes/NAME.toml       the keys of [themes.NAME]
//!   themes/NAME/theme.toml the same, as a theme pack: the image sits next to it (`background_image = "bg.png"`)
//!   layouts/NAME.toml      the keys of [layouts.NAME]
//! ```
//!
//! Precedence, lowest to highest: drop-in files, `include`d files, the main file. Tables are merged
//! key by key; arrays and scalars are replaced.

use std::path::{Path, PathBuf};

use termira_toml::{Table, Value};

use crate::ConfigError;

pub fn merge(base: &mut Table, over: Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(Value::Table(b)), Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

fn read_table(path: &Path) -> Result<Table, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|e| ConfigError::Io(path.to_path_buf(), e))?;
    text.parse::<Table>().map_err(|e| ConfigError::Parse(path.to_path_buf(), Box::new(termira_toml::LoadError::Parse(e))))
}

fn toml_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(|s| (s.to_string(), p.clone())))
        .collect();
    v.sort();
    v
}

/// Main file with its `include`s resolved (depth-limited, cycles rejected).
fn with_includes(path: &Path, depth: usize, seen: &mut Vec<PathBuf>) -> Result<Table, ConfigError> {
    if depth > 8 {
        return Err(ConfigError::Invalid(format!("{}: includes nested too deeply", path.display())));
    }
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if seen.contains(&canon) {
        return Err(ConfigError::Invalid(format!("{}: include cycle", path.display())));
    }
    seen.push(canon);
    let mut main = read_table(path)?;
    let mut base = Table::new();
    if let Some(inc) = main.remove("include") {
        let Value::Array(list) = inc else {
            return Err(ConfigError::Invalid(format!("{}: `include` must be a list of file names", path.display())));
        };
        let dir = path.parent().unwrap_or(Path::new("."));
        for f in list {
            let Value::String(name) = f else {
                return Err(ConfigError::Invalid(format!("{}: `include` entries must be strings", path.display())));
            };
            let inc_path = if Path::new(&name).is_absolute() { PathBuf::from(&name) } else { dir.join(&name) };
            let t = with_includes(&inc_path, depth + 1, seen)?;
            merge(&mut base, t);
        }
    }
    merge(&mut base, main);
    seen.pop();
    Ok(base)
}

fn put(root: &mut Table, section: &str, name: &str, t: Table) {
    if !root.contains_key(section) {
        root.insert(section, Value::Table(Table::new()));
    }
    let sec = root.get_mut(section);
    if let Some(Value::Table(s)) = sec {
        match s.get_mut(name) {
            Some(Value::Table(existing)) => merge(existing, t),
            _ => {
                s.insert(name.to_string(), Value::Table(t));
            }
        }
    }
}

/// Resolve `extends = "other"` between profiles (child keys override the parent's).
fn resolve_extends(profiles: &mut Table) -> Result<(), ConfigError> {
    fn resolve(name: &str, profiles: &Table, stack: &mut Vec<String>) -> Result<Table, ConfigError> {
        if stack.iter().any(|s| s == name) {
            return Err(ConfigError::Invalid(format!("profiles: `extends` cycle through `{name}`")));
        }
        let Some(Value::Table(own)) = profiles.get(name) else {
            return Err(ConfigError::Invalid(format!("profiles: `extends = \"{name}\"` names an unknown profile")));
        };
        let mut own = own.clone();
        let parent = own.remove("extends");
        let mut out = Table::new();
        if let Some(p) = parent {
            let Value::String(pn) = p else {
                return Err(ConfigError::Invalid(format!("profiles.{name}: `extends` must be a profile name")));
            };
            stack.push(name.to_string());
            out = resolve(&pn, profiles, stack)?;
            stack.pop();
        }
        merge(&mut out, own);
        Ok(out)
    }
    // The built-in `default` profile always exists, so `extends = "default"` works without defining it.
    if !profiles.contains_key("default") {
        profiles.insert("default", Value::Table(Table::new()));
    }
    let names: Vec<String> = profiles.keys().map(str::to_string).collect();
    let mut resolved = Table::new();
    for n in &names {
        resolved.insert(n.clone(), Value::Table(resolve(n, profiles, &mut vec![])?));
    }
    *profiles = resolved;
    Ok(())
}

/// Load `path` and its drop-in directories into one table, ready for deserialisation.
pub fn load_table(path: &Path) -> Result<Table, ConfigError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut root = Table::new();
    // Drop-ins have the lowest precedence.
    let kb = dir.join("keybindings.toml");
    if kb.is_file() {
        let t = read_table(&kb)?;
        let mut w = Table::new();
        // Accept both `[keybindings]` inside the file and bare `action = [...]` entries.
        let inner = match t.get("keybindings") {
            Some(Value::Table(i)) => i.clone(),
            _ => t,
        };
        w.insert("keybindings", Value::Table(inner));
        merge(&mut root, w);
    }
    for (section, sub) in [("profiles", "profiles"), ("themes", "themes"), ("layouts", "layouts")] {
        for (name, p) in toml_files(&dir.join(sub)) {
            put(&mut root, section, &name, read_table(&p)?);
        }
    }
    // Theme packs: themes/NAME/theme.toml next to its image; a relative `background_image` is
    // resolved against the pack directory.
    if let Ok(rd) = std::fs::read_dir(dir.join("themes")) {
        let mut packs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.join("theme.toml").is_file()).collect();
        packs.sort();
        for pack in packs {
            let Some(name) = pack.file_name().and_then(|s| s.to_str()).map(str::to_string) else { continue };
            let mut t = read_table(&pack.join("theme.toml"))?;
            if let Some(Value::String(img)) = t.get("background_image") {
                if !img.is_empty() && !img.starts_with('/') && !img.starts_with("~/") {
                    // Stay inside the pack: no `..`, no root or prefix components.
                    let inside = Path::new(img.as_str()).components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
                    if !inside {
                        return Err(ConfigError::Invalid(format!("{}: background_image `{img}` must stay inside the theme pack", pack.join("theme.toml").display())));
                    }
                    let abs = pack.join(img).to_string_lossy().into_owned();
                    t.insert("background_image", Value::String(abs));
                } else if img.starts_with('/') || img.starts_with("~/") {
                    return Err(ConfigError::Invalid(format!("{}: a theme pack's background_image must be relative to the pack", pack.join("theme.toml").display())));
                }
            }
            put(&mut root, "themes", &name, t);
        }
    }
    merge(&mut root, with_includes(path, 0, &mut vec![])?);
    if let Some(Value::Table(p)) = root.get_mut("profiles") {
        resolve_extends(p)?;
    }
    crate::legacy::relocate(&mut root);
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("termira-layered-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn merge_is_deep_and_replaces_scalars() {
        let mut a: Table = "[x]\na = 1\nb = 2\n[y]\nz = [1]".parse().unwrap();
        let b: Table = "[x]\nb = 3\n[y]\nz = [2, 3]".parse().unwrap();
        merge(&mut a, b);
        let x = a["x"].as_table().unwrap();
        assert_eq!(x["a"].as_integer(), Some(1));
        assert_eq!(x["b"].as_integer(), Some(3));
        assert_eq!(a["y"].as_table().unwrap()["z"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn theme_pack_directory_resolves_its_image() {
        let d = tmp("pack");
        std::fs::create_dir_all(d.join("themes/ocean")).unwrap();
        let pal = "[\"#000000\",\"#111111\",\"#222222\",\"#333333\",\"#444444\",\"#555555\",\"#666666\",\"#777777\",\"#888888\",\"#999999\",\"#aaaaaa\",\"#bbbbbb\",\"#cccccc\",\"#dddddd\",\"#eeeeee\",\"#ffffff\"]";
        std::fs::write(
            d.join("themes/ocean/theme.toml"),
            format!("foreground=\"#ffffff\"\nbackground=\"#000000\"\ncursor=\"#ffffff\"\nselection_bg=\"#333333\"\npalette={pal}\nbackground_image=\"bg.png\"\nbackground_layout=\"fit\"\n"),
        )
        .unwrap();
        std::fs::write(d.join("config.toml"), "").unwrap();
        let t = load_table(&d.join("config.toml")).unwrap();
        let ocean = t["themes"].as_table().unwrap()["ocean"].as_table().unwrap().clone();
        assert_eq!(ocean["background_image"].as_str(), Some(d.join("themes/ocean/bg.png").to_str().unwrap()));
        let cfg = crate::Config::load(&d.join("config.toml")).unwrap();
        let th = cfg.theme("ocean").unwrap();
        assert_eq!(th.background_layout, Some(crate::BackgroundLayout::Fit));
    }

    #[test]
    fn theme_pack_refuses_an_image_outside_the_pack() {
        let d = tmp("packesc");
        std::fs::create_dir_all(d.join("themes/bad")).unwrap();
        std::fs::write(d.join("config.toml"), "").unwrap();
        for img in ["../../secret.png", "/etc/passwd", "~/x.png"] {
            std::fs::write(d.join("themes/bad/theme.toml"), format!("background_image=\"{img}\"\n")).unwrap();
            assert!(load_table(&d.join("config.toml")).is_err(), "{img}");
        }
    }

    #[test]
    fn drop_in_dirs_include_and_extends() {
        let d = tmp("a");
        std::fs::create_dir_all(d.join("profiles")).unwrap();
        std::fs::create_dir_all(d.join("themes")).unwrap();
        std::fs::write(d.join("profiles/work.toml"), "font_size = 14.0\nscrollback_lines = 5000\n").unwrap();
        std::fs::write(d.join("profiles/root.toml"), "extends = \"work\"\ndark_theme = \"mine\"\n").unwrap();
        std::fs::write(d.join("themes/mine.toml"), "foreground=\"#ffffff\"\nbackground=\"#000000\"\ncursor=\"#ffffff\"\nselection_bg=\"#333333\"\npalette=[\"#000000\",\"#111111\",\"#222222\",\"#333333\",\"#444444\",\"#555555\",\"#666666\",\"#777777\",\"#888888\",\"#999999\",\"#aaaaaa\",\"#bbbbbb\",\"#cccccc\",\"#dddddd\",\"#eeeeee\",\"#ffffff\"]\n").unwrap();
        std::fs::write(d.join("extra.toml"), "[profiles.work]\nfont_size = 15.0\n").unwrap();
        std::fs::write(d.join("keybindings.toml"), "copy = [\"ctrl+alt+c\"]\n").unwrap();
        std::fs::write(d.join("config.toml"), "include = [\"extra.toml\"]\n[profiles.work]\ncursor_shape = \"beam\"\n").unwrap();
        let t = load_table(&d.join("config.toml")).unwrap();
        let profiles = t["profiles"].as_table().unwrap();
        let root = profiles["root"].as_table().unwrap();
        // inherited from work, with the include overriding the drop-in
        assert_eq!(root["font_size"].as_float(), Some(15.0));
        assert_eq!(root["scrollback_lines"].as_integer(), Some(5000));
        assert_eq!(root["cursor_shape"].as_str(), Some("beam"));
        assert_eq!(root["dark_theme"].as_str(), Some("mine"));
        assert!(!root.contains_key("extends"));
        assert!(t["themes"].as_table().unwrap().contains_key("mine"));
        assert_eq!(t["keybindings"].as_table().unwrap()["copy"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn extends_the_implicit_default_profile() {
        let d = tmp("e");
        std::fs::write(d.join("config.toml"), "[profiles.prod]\nextends = \"default\"\nfont_size = 9.0\n").unwrap();
        let t = load_table(&d.join("config.toml")).unwrap();
        assert_eq!(t["profiles"]["prod"]["font_size"].as_float(), Some(9.0));
    }

    #[test]
    fn cycles_and_unknown_parents_are_errors() {
        let d = tmp("b");
        std::fs::create_dir_all(d.join("profiles")).unwrap();
        std::fs::write(d.join("profiles/a.toml"), "extends = \"b\"\n").unwrap();
        std::fs::write(d.join("profiles/b.toml"), "extends = \"a\"\n").unwrap();
        std::fs::write(d.join("config.toml"), "").unwrap();
        assert!(load_table(&d.join("config.toml")).unwrap_err().to_string().contains("cycle"));
        let d = tmp("c");
        std::fs::write(d.join("config.toml"), "[profiles.x]\nextends = \"nope\"\n").unwrap();
        assert!(load_table(&d.join("config.toml")).is_err());
        let d = tmp("d");
        std::fs::write(d.join("config.toml"), "include = [\"config.toml\"]\n").unwrap();
        assert!(load_table(&d.join("config.toml")).unwrap_err().to_string().contains("cycle"));
    }
}
