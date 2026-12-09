//! `termira config ...`: validation, display, differences, reading and writing keys,
//! import from other terminals and lists. Option declarations are in `termira-cli`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use termira_cli::config_cmd::{ConfigArgs, ConfigCmd};
use termira_cli::Cli;
use termira_config::keys::{Action, KeyMap};
use termira_config::Config;

use crate::{EXIT_ERROR, EXIT_USAGE, config_path, load_config, out};

pub(crate) fn run(cli: &Cli, args: &ConfigArgs) -> ExitCode {
    // Like Unix tools: `config list-keys | head` stops without a message when the pipe closes.
    // SAFETY: restores the default behaviour of the SIGPIPE signal, with no pointer and no shared state.
    #[cfg(unix)]
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let path = config_path(cli);
    match &args.command {
        ConfigCmd::Path => {
            println!("{}", path.display());
            ExitCode::SUCCESS
        }
        ConfigCmd::Init => init(&path),
        ConfigCmd::Validate => validate(&path),
        ConfigCmd::Show { effective } => show(cli, &path, *effective),
        ConfigCmd::Diff => diff(cli),
        ConfigCmd::Get { key } => get(cli, key),
        ConfigCmd::Set { key, value } => set(&path, key, value),
        ConfigCmd::Import { format, file } => import(format, file.as_deref()),
        ConfigCmd::ListFonts => list_fonts(),
        ConfigCmd::ListActions => {
            for a in Action::ALL {
                println!("{}\t{}", a.name(), a.doc());
            }
            println!("goto-tab-1..9\tSwitch to tab N");
            ExitCode::SUCCESS
        }
        cmd => with_config(cli, |c| match cmd {
            ConfigCmd::ListProfiles => list_profiles(c),
            ConfigCmd::ListLayouts => list_layouts(c),
            ConfigCmd::ListThemes => list_themes(c),
            ConfigCmd::ListKeys => list_keys(c),
            _ => unreachable!(),
        }),
    }
}

fn with_config(cli: &Cli, f: impl FnOnce(&Config) -> ExitCode) -> ExitCode {
    match load_config(cli) {
        Ok(c) => f(&c),
        Err(e) => {
            eprintln!("termira: {e}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

fn init(path: &Path) -> ExitCode {
    if path.exists() {
        eprintln!("termira: {} already exists, not overwriting", path.display());
        return ExitCode::from(EXIT_ERROR);
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    match std::fs::write(path, termira_config::EXAMPLE_CONFIG) {
        Ok(()) => {
            println!("wrote {}", path.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("termira: cannot write {}: {e}", path.display());
            ExitCode::from(EXIT_ERROR)
        }
    }
}

/// Unknown keys, out-of-range values (schema), then a real load (structure errors).
fn validate(path: &Path) -> ExitCode {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!("{}: no file, the defaults apply", path.display());
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("termira: cannot read {}: {e}", path.display());
            return ExitCode::from(EXIT_ERROR);
        }
    };
    let issues = termira_config::schema::validate_str(&text);
    let load = Config::load(path);
    for i in &issues {
        eprintln!("{}: {i}", path.display());
    }
    // Schema problems already say everything; the load error only adds what they did not see.
    if let (Err(e), true) = (&load, issues.is_empty()) {
        eprintln!("{}: {e}", path.display());
    }
    if issues.is_empty() && load.is_ok() {
        println!("{}: ok", path.display());
        ExitCode::SUCCESS
    } else {
        ExitCode::from(EXIT_USAGE)
    }
}

fn show(cli: &Cli, path: &Path, effective: bool) -> ExitCode {
    if effective {
        return with_config(cli, |c| {
            out(&c.to_toml());
            ExitCode::SUCCESS
        });
    }
    match std::fs::read_to_string(path) {
        Ok(t) => {
            out(&t);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("termira: cannot read {}: {e} (try `config show --effective`)", path.display());
            ExitCode::from(EXIT_ERROR)
        }
    }
}

/// Flattens a TOML value into `path = value` (arrays of tables: `path[i]`).
fn flatten(v: &termira_toml::Value, path: &mut Vec<String>, out: &mut std::collections::BTreeMap<String, String>) {
    match v {
        termira_toml::Value::Table(t) if !t.is_empty() => {
            for (k, c) in t.iter() {
                path.push(k.to_string());
                flatten(c, path, out);
                path.pop();
            }
        }
        termira_toml::Value::Array(a) if a.iter().any(|e| e.as_table().is_some()) => {
            for (i, c) in a.iter().enumerate() {
                path.push(format!("[{i}]"));
                flatten(c, path, out);
                path.pop();
            }
        }
        other => {
            out.insert(path.join(".").replace(".[", "["), termira_toml::inline_value(other));
        }
    }
}

fn effective_value(c: &Config) -> Option<termira_toml::Value> {
    termira_toml::parse(&c.to_toml()).ok()
}

fn diff(cli: &Cli) -> ExitCode {
    with_config(cli, |c| {
        let (Some(now), Some(def)) = (effective_value(c), effective_value(&Config::default())) else {
            eprintln!("termira: cannot compare the configuration");
            return ExitCode::from(EXIT_ERROR);
        };
        let (mut a, mut b) = (Default::default(), Default::default());
        flatten(&def, &mut Vec::new(), &mut a);
        flatten(&now, &mut Vec::new(), &mut b);
        let mut n = 0;
        for k in a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>() {
            match (a.get(k), b.get(k)) {
                (Some(x), Some(y)) if x != y => println!("~ {k}: {x} -> {y}"),
                (Some(x), None) => println!("- {k} (default {x})"),
                (None, Some(y)) => println!("+ {k} = {y}"),
                _ => continue,
            }
            n += 1;
        }
        if n == 0 {
            println!("no difference with the defaults");
        }
        ExitCode::SUCCESS
    })
}

fn get(cli: &Cli, key: &str) -> ExitCode {
    with_config(cli, |c| match effective_value(c).and_then(|v| v.get_path(key).cloned()) {
        Some(v) => {
            println!("{}", termira_toml::inline_value(&v));
            ExitCode::SUCCESS
        }
        None => {
            let hint = match termira_config::legacy::new_path(key) {
                Some(n) => format!("\n`{key}` moved to `{n}` (format version 2)"),
                None => termira_config::schema::help_for(key).map(|h| format!("\n{h}")).unwrap_or_default(),
            };
            eprintln!("termira: no value for `{key}`{hint}");
            ExitCode::from(EXIT_ERROR)
        }
    })
}

/// Writes `key = value` while keeping comments and formatting (logic shared with the preferences).
fn set(path: &Path, key: &str, value: &str) -> ExitCode {
    let (file, _) = termira_config::edit_file::target_of(path, key);
    match termira_config::edit_file::set_setting(path, key, value) {
        Ok(()) => {
            println!("{key} set in {}", file.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("termira: {e}");
            eprintln!("termira: not written, the file is unchanged");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

/// Usual location of another terminal's file.
pub(crate) fn default_source(format: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let cfg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    let list: Vec<PathBuf> = match format {
        "alacritty" => vec![cfg.join("alacritty/alacritty.toml")],
        "ghostty" => vec![cfg.join("ghostty/config")],
        "kitty" => vec![cfg.join("kitty/kitty.conf")],
        "terminator" => vec![cfg.join("terminator/config"), home.join(".terminator/config")],
        // WezTerm's own search order (wezterm.org, "Configuration Files").
        "wezterm" => {
            let mut l: Vec<PathBuf> = std::env::var_os("WEZTERM_CONFIG_FILE").map(PathBuf::from).into_iter().collect();
            l.push(cfg.join("wezterm/wezterm.lua"));
            l.push(home.join(".wezterm.lua"));
            l
        }
        _ => vec![],
    };
    list.into_iter().find(|p| p.exists())
}

fn import(format: &str, file: Option<&Path>) -> ExitCode {
    let Some(path) = file.map(Path::to_path_buf).or_else(|| default_source(format)) else {
        eprintln!("termira: no {format} configuration found, give its path");
        return ExitCode::from(EXIT_USAGE);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("termira: cannot read {}: {e}", path.display());
            return ExitCode::from(EXIT_ERROR);
        }
    };
    match convert(format, &path, &text) {
        Ok(r) => {
            for w in &r.warnings {
                eprintln!("termira: note: {w}");
            }
            out(&r.config.to_toml());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("termira: {}: {e}", path.display());
            ExitCode::from(EXIT_USAGE)
        }
    }
}

/// Convert the text of another terminal's file (included files are read next to `path`).
pub(crate) fn convert(format: &str, path: &Path, text: &str) -> Result<termira_config::import::Imported, String> {
    let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let resolver = termira_config::import::fs_resolver(&base);
    match format {
        "alacritty" => termira_config::import::alacritty::from_alacritty_with(text, Some(&resolver)),
        "ghostty" => Ok(termira_config::import::ghostty::from_ghostty_with(text, Some(&resolver))),
        "kitty" => Ok(termira_config::import::kitty::from_kitty_with(text, Some(&resolver))),
        "iterm2" => termira_config::import::iterm2::from_iterm2(text),
        "wezterm" => Ok(termira_config::import::wezterm::from_wezterm(text)),
        _ => Ok(termira_config::import::from_terminator(text)),
    }
}

/// Writes into `cfg_path` every value of an import that differs from the defaults, keeping the file's comments; a copy of the
/// previous file goes to `config.toml.bak-import-FORMAT` first. All or nothing: on an invalid result the file is unchanged.
/// Returns the keys written and the ones skipped (arrays of tables such as `[[launcher]]`, which `set` does not write).
pub(crate) fn apply_import(cfg_path: &Path, fmt: &str, imported: &Config) -> Result<(Vec<String>, Vec<String>), String> {
    let (Some(new), Some(def)) = (effective_value(imported), effective_value(&Config::default())) else {
        return Err("cannot read the converted configuration".into());
    };
    let (mut a, mut b) = (Default::default(), Default::default());
    flatten(&def, &mut Vec::new(), &mut a);
    flatten(&new, &mut Vec::new(), &mut b);
    let (mut pairs, mut skipped) = (Vec::new(), Vec::new());
    for (k, v) in &b {
        if a.get(k) == Some(v) {
            continue;
        }
        if k.contains('[') {
            skipped.push(k.clone());
        } else {
            pairs.push((k.clone(), v.clone()));
        }
    }
    if pairs.is_empty() {
        return Ok((Vec::new(), skipped));
    }
    if cfg_path.exists() {
        let bak = cfg_path.with_file_name(format!(
            "{}.bak-import-{fmt}",
            cfg_path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| "config.toml".into())
        ));
        std::fs::copy(cfg_path, &bak).map_err(|e| format!("cannot back up to {}: {e}", bak.display()))?;
    }
    termira_config::edit_file::set_keys(cfg_path, &pairs)?;
    Ok((pairs.into_iter().map(|(k, _)| k).collect(), skipped))
}

fn list_fonts() -> ExitCode {
    let mut names: Vec<String> = termira_font::discover::scan_dirs(&termira_font::discover::font_dirs())
        .into_iter()
        .filter(|f| f.monospaced)
        .map(|f| f.names.family)
        .collect();
    names.sort();
    names.dedup();
    for n in names {
        println!("{n}");
    }
    ExitCode::SUCCESS
}

fn list_profiles(c: &Config) -> ExitCode {
    for n in c.profiles.keys() {
        println!("{n}{}", if *n == c.default_profile { " (default)" } else { "" });
    }
    ExitCode::SUCCESS
}

fn list_layouts(c: &Config) -> ExitCode {
    for (n, l) in &c.layouts {
        let panes: usize = l.tabs.iter().filter_map(|t| t.root.as_ref()).map(|r| r.pane_count()).sum();
        println!("{n}\t{} tab(s), {panes} pane(s)\t{}", l.tabs.len(), l.description.clone().unwrap_or_default());
    }
    ExitCode::SUCCESS
}

fn list_themes(c: &Config) -> ExitCode {
    for n in termira_config::theme::BUILTIN {
        println!("{n}");
    }
    for n in c.themes.keys() {
        println!("{n} (custom)");
    }
    ExitCode::SUCCESS
}

fn list_keys(c: &Config) -> ExitCode {
    let km = c.keymap().unwrap_or_else(|_| KeyMap::defaults());
    for a in Action::ALL {
        let ch = km.chords_for(*a);
        if !ch.is_empty() {
            println!("{}\t{}", a.name(), ch.join(", "));
        }
    }
    for n in 1..=9u8 {
        let a = Action::GotoTab(n);
        println!("{}\t{}", a.name(), km.chords_for(a).join(", "));
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn import_is_written_into_the_file_with_a_backup() {
        let dir = std::env::temp_dir().join(format!("termira-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.toml");
        std::fs::write(&cfg, "# my comment\n[appearance]\npadding = 7.0\n").unwrap();
        let lua = "local wezterm = require 'wezterm'\nlocal act = wezterm.action\nlocal config = wezterm.config_builder()\nconfig.font_size = 13\nconfig.colors = { foreground = '#c0c0c0', background = '#101010', split = '#3daee9' }\nconfig.keys = { { key = 'e', mods = 'CTRL|SHIFT', action = act.SplitPane { direction = 'Right' } } }\nreturn config\n";
        let r = convert("wezterm", &dir.join("wezterm.lua"), lua).unwrap();
        let (keys, _) = apply_import(&cfg, "wezterm", &r.config).unwrap();
        assert!(keys.iter().any(|k| k == "profiles.default.font_size"), "{keys:?}");
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("# my comment"));
        let c = Config::parse(&text).unwrap();
        assert_eq!(c.profiles["default"].font_size, 13.0);
        assert_eq!(c.window.separator_color, "#3daee9");
        assert_eq!(c.profiles["default"].dark_theme, "imported-wezterm");
        assert_eq!(c.profiles["default"].padding, 7.0, "the old [appearance] value is still read");
        assert!(c.keybindings["split-vertical"].contains(&"ctrl+shift+e".to_string()));
        assert!(std::fs::read_to_string(dir.join("config.toml.bak-import-wezterm")).unwrap().contains("padding = 7.0"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
