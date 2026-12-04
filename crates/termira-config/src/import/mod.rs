//! Configuration and theme importers.
//!
//! Each importer reads the text of another terminal's file and returns an [`Imported`]:
//! the resulting [`Config`] and a [`Report`] with three states (converted / approximated /
//! no match). Importers never read the disk themselves: included files
//! (`config-file`, `include`, `import`) go through a [`Resolver`] supplied by the caller,
//! which keeps the code testable and free of side effects.

pub mod alacritty;
pub mod ghostty;
pub mod iterm2;
pub mod kitty;
pub mod report;
pub mod terminator;
pub mod themes;
pub mod value;
pub mod wezterm;

use std::path::{Path, PathBuf};

pub use report::{Entry, Report, Status};
pub use terminator::from_terminator;

use crate::keys::{Action, Chord};
use crate::{Config, Profile};
use themes::ThemeBuilder;

/// Result of a configuration import.
#[derive(Debug, Clone)]
pub struct Imported {
    pub config: Config,
    /// Everything that was not converted exactly, one line per entry (compatibility).
    pub warnings: Vec<String>,
    pub report: Report,
}

/// Supply the text of an included file from the string written in the configuration.
pub type Resolver<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Resolver that reads the disk: paths relative to `base`, `~` expanded.
pub fn fs_resolver(base: &Path) -> impl Fn(&str) -> Option<String> {
    let base: PathBuf = base.to_path_buf();
    move |name: &str| {
        let p = if let Some(rest) = name.strip_prefix("~/") {
            PathBuf::from(std::env::var_os("HOME")?).join(rest)
        } else {
            let p = PathBuf::from(name);
            if p.is_absolute() { p } else { base.join(p) }
        };
        std::fs::read_to_string(p).ok()
    }
}

/// Maximum depth of nested includes (protects against cycles).
pub const MAX_INCLUDE_DEPTH: usize = 8;

/// Context shared by the importers.
pub(crate) struct Ctx {
    pub cfg: Config,
    pub rep: Report,
    pub theme: ThemeBuilder,
    source: &'static str,
}

impl Ctx {
    pub fn new(source: &'static str) -> Ctx {
        Ctx { cfg: Config::default(), rep: Report::new(source), theme: ThemeBuilder::default(), source }
    }

    pub fn profile(&mut self) -> &mut Profile {
        self.cfg.profiles.get_mut("default").expect("default profile")
    }

    /// Add `chord` to `action`; refuse (and report) a chord that cannot be parsed or that conflicts.
    pub fn bind(&mut self, src_key: &str, action: &str, chord: &str) -> bool {
        let Ok(c) = Chord::parse(chord) else {
            self.rep.unmapped(src_key, format!("key combination `{chord}` is not representable"));
            return false;
        };
        if Action::parse(action).is_none() {
            self.rep.unmapped(src_key, format!("internal: unknown action `{action}`"));
            return false;
        }
        let c = c.to_string();
        let existed = self.cfg.keybindings.contains_key(action);
        let list = self.cfg.keybindings.entry(action.to_string()).or_default();
        if list.contains(&c) {
            self.rep.converted(src_key, format!("{c} -> {action}"));
            return true;
        }
        list.push(c.clone());
        if self.cfg.keymap().is_err() {
            let list = self.cfg.keybindings.get_mut(action).unwrap();
            list.retain(|x| x != &c);
            if !existed {
                self.cfg.keybindings.remove(action);
            }
            self.rep.unmapped(src_key, format!("{c} -> {action} conflicts with another binding"));
            return false;
        }
        self.rep.converted(src_key, format!("{c} -> {action}"));
        true
    }

    /// Approximate cells as pixels (font in points, 96 dpi, cell ~0.6 x 1.2 em).
    pub fn set_window_cells(&mut self, src_key: &str, cols: u32, rows: u32) {
        let (size, lh) = {
            let p = self.profile();
            (p.font_size, p.line_height)
        };
        let w = (cols as f32 * size * 0.8).round().clamp(200.0, 8000.0) as u32;
        let h = (rows as f32 * size * 1.6 * lh).round().clamp(120.0, 8000.0) as u32;
        self.cfg.appearance.window_width = w;
        self.cfg.appearance.window_height = h;
        self.rep.approximated(src_key, format!("{cols}x{rows} cells estimated as {w}x{h} px"));
    }

    pub fn finish(mut self) -> Imported {
        if self.theme.touched() {
            let th = self.theme.finish(&mut self.rep);
            let name = format!("imported-{}", self.source);
            self.cfg.themes.insert(name.clone(), th);
            self.profile().theme = Some(name);
        }
        if let Err(e) = self.cfg.validate() {
            // Safeguard: an import must never produce an invalid configuration.
            self.cfg.keybindings.clear();
            self.rep.unmapped("keybindings", format!("all key bindings dropped: {e}"));
            if self.cfg.validate().is_err() {
                self.cfg = Config::default();
                self.rep.unmapped("config", "result was invalid, defaults used");
            }
        }
        let warnings = self.rep.warnings();
        Imported { config: self.cfg, warnings, report: self.rep }
    }
}

/// Build a `ctrl+shift+x` chord from source modifiers and a key name.
pub(crate) fn make_chord(mods: &[&str], key: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for m in mods {
        let n = match m.trim().to_lowercase().as_str() {
            "ctrl" | "control" | "ctl" | "primary" => "ctrl",
            "shift" => "shift",
            "alt" | "opt" | "option" | "meta" | "mod1" => "alt",
            "super" | "cmd" | "command" | "win" | "mod4" | "logo" => "super",
            "" => continue,
            _ => return None,
        };
        if !parts.contains(&n) {
            parts.push(n);
        }
    }
    let mut out = parts.join("+");
    if !out.is_empty() {
        out.push('+');
    }
    out.push_str(key);
    Chord::parse(&out).ok().map(|c| c.to_string())
}

/// Parse a TOML document and return its root table (the error is readable text).
pub fn parse_table(text: &str) -> Result<termira_toml::Table, String> {
    match termira_toml::parse(text) {
        Ok(termira_toml::Value::Table(t)) => Ok(t),
        Ok(_) => Err("the document root is not a table".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Lenient text boolean.
pub(crate) fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "true" | "yes" | "on" | "1" | "y" => Some(true),
        "false" | "no" | "off" | "0" | "n" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_chord_normalises() {
        assert_eq!(make_chord(&["Control", "Shift"], "c").as_deref(), Some("ctrl+shift+c"));
        assert_eq!(make_chord(&["Command"], "t").as_deref(), Some("super+t"));
        assert_eq!(make_chord(&["Option"], "Left").as_deref(), Some("alt+left"));
        assert_eq!(make_chord(&[], "F11").as_deref(), Some("f11"));
        assert_eq!(make_chord(&["Hyper"], "x"), None);
        assert_eq!(make_chord(&["ctrl", "ctrl"], "x").as_deref(), Some("ctrl+x"));
        assert_eq!(make_chord(&["ctrl"], "nonexistentkey"), None);
    }

    #[test]
    fn bool_parse() {
        assert_eq!(parse_bool("Yes"), Some(true));
        assert_eq!(parse_bool("off"), Some(false));
        assert_eq!(parse_bool("maybe"), None);
    }

    #[test]
    fn bind_rejects_conflicts_and_unknown() {
        let mut c = Ctx::new("test");
        assert!(c.bind("a", "copy", "ctrl+shift+y"));
        assert!(!c.bind("b", "paste", "ctrl+shift+y"));
        assert!(!c.bind("c", "no-such-action", "ctrl+q"));
        assert!(!c.bind("d", "copy", "ctrl+bogus"));
        assert!(c.rep.has(Status::Unmapped, "b"));
        assert!(c.finish().config.keymap().is_ok());
    }

    #[test]
    fn window_cells_estimate() {
        let mut c = Ctx::new("test");
        c.set_window_cells("w", 80, 24);
        assert_eq!(c.cfg.appearance.window_width, 640);
        assert!(c.rep.has(Status::Approximated, "w"));
    }
}
