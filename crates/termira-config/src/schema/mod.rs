//! Configuration schema: one Rust descriptor of EVERY key.
//!
//! [`KEYS`] is the source of truth for:
//! * validating a TOML document ([`validate_table`], [`validate_str`]) with suggestions;
//! * the hand-written JSON Schema ([`json_schema`]);
//! * inline help ([`help_for`], [`help_text`]);
//! * the future preferences window ([`by_category`], [`Key::kind`], bounds, defaults).
//!
//! Paths use `*` for a free name (`profiles.*.font_size`) and `[]` for an array
//! of tables (`launch_menu[].name`). Tests compare the descriptor with the real structures
//! (keys, types, defaults, enumeration variants, bounds applied by `Config::validate`).

pub mod auto_profile;
mod json;
mod table;

use std::fmt::Write as _;

use termira_toml::suggest::levenshtein;

/// English name of a TOML value's type, for messages.
pub(crate) fn type_str(v: &termira_toml::Value) -> &'static str {
    match v {
        termira_toml::Value::String(_) => "a string",
        termira_toml::Value::Integer(_) => "an integer",
        termira_toml::Value::Float(_) => "a float",
        termira_toml::Value::Boolean(_) => "a boolean",
        termira_toml::Value::Datetime(_) => "a date-time",
        termira_toml::Value::Array(_) => "an array",
        termira_toml::Value::Table(_) => "a table",
    }
}

use crate::theme::Rgb;

pub use json::json_schema;
pub use table::KEYS;

/// Value type of a key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Bool,
    Int,
    Float,
    Str,
    /// String from a closed list.
    Enum(&'static [&'static str]),
    StrList,
    /// A string or a list of strings (`auto_profile` patterns).
    StrOrList,
    /// Colour `#rrggbb`.
    Color,
    /// Exactly 16 colours.
    ColorList,
    /// Free subtree, validated by another component (layouts).
    Any,
}

impl Kind {
    pub fn name(&self) -> String {
        match self {
            Kind::Bool => "bool".into(),
            Kind::Int => "integer".into(),
            Kind::Float => "number".into(),
            Kind::Str => "string".into(),
            Kind::Enum(v) => v.join(" | "),
            Kind::StrList => "list of strings".into(),
            Kind::StrOrList => "string or list of strings".into(),
            Kind::Color => "colour (#rrggbb)".into(),
            Kind::ColorList => "list of 16 colours".into(),
            Kind::Any => "table".into(),
        }
    }
}

/// Declared default value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lit {
    /// No default: optional key with no value, or required.
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(&'static str),
    StrList(&'static [&'static str]),
}

impl Lit {
    pub fn to_value(&self) -> Option<termira_toml::Value> {
        Some(match self {
            Lit::None => return None,
            Lit::Bool(b) => termira_toml::Value::Boolean(*b),
            Lit::Int(i) => termira_toml::Value::Integer(*i),
            Lit::Float(f) => termira_toml::Value::Float(*f),
            Lit::Str(s) => termira_toml::Value::String((*s).to_string()),
            Lit::StrList(l) => termira_toml::Value::Array(l.iter().map(|s| termira_toml::Value::String((*s).to_string())).collect()),
        })
    }
    pub fn display(&self) -> String {
        match self {
            Lit::None => "(none)".into(),
            Lit::Bool(b) => b.to_string(),
            Lit::Int(i) => i.to_string(),
            Lit::Float(f) => format!("{f:?}"),
            Lit::Str(s) => format!("{s:?}"),
            Lit::StrList(l) => format!("{l:?}"),
        }
    }
}

/// Section of the preferences window and of the help.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    General,
    Window,
    Profile,
    Colors,
    Keys,
    Broadcast,
    Session,
    Hints,
    Quake,
    Layouts,
    Launcher,
    /// Tracking of command-line agents (`agents.*`) and the built-in assistant (`assistant.*`).
    Agents,
    /// Keys handled before deserialisation: `version`, `include`, `extends`, `auto_profile`.
    Meta,
}

impl Category {
    pub const ALL: &'static [Category] = &[
        Category::General,
        Category::Window,
        Category::Profile,
        Category::Colors,
        Category::Keys,
        Category::Broadcast,
        Category::Session,
        Category::Hints,
        Category::Quake,
        Category::Layouts,
        Category::Launcher,
        Category::Agents,
        Category::Meta,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Category::General => "General",
            Category::Window => "Window",
            Category::Profile => "Profiles",
            Category::Colors => "Colours and themes",
            Category::Keys => "Keys",
            Category::Broadcast => "Broadcast",
            Category::Session => "Sessions",
            Category::Hints => "Hints",
            Category::Quake => "Drop-down window",
            Category::Layouts => "Layouts",
            Category::Launcher => "Launcher",
            Category::Agents => "Agents",
            Category::Meta => "File structure",
        }
    }
}

/// Descriptor of a key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub path: &'static str,
    pub kind: Kind,
    pub default: Lit,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub category: Category,
    pub description: &'static str,
    /// Required in its table (e.g. `launch_menu[].name`).
    pub required: bool,
}

impl Key {
    pub const fn new(path: &'static str, kind: Kind, default: Lit, category: Category, description: &'static str) -> Key {
        Key { path, kind, default, min: None, max: None, category, description, required: false }
    }
    pub const fn range(mut self, min: f64, max: f64) -> Key {
        self.min = Some(min);
        self.max = Some(max);
        self
    }
    pub const fn req(mut self) -> Key {
        self.required = true;
        self
    }
    pub fn segments(&self) -> Vec<&'static str> {
        self.path.split('.').collect()
    }
}

/// Every key of a section, in declaration order.
pub fn by_category() -> Vec<(Category, Vec<&'static Key>)> {
    Category::ALL.iter().map(|c| (*c, KEYS.iter().filter(|k| k.category == *c).collect())).collect()
}

fn seg_match(pat: &[&str], path: &[String]) -> bool {
    pat.len() == path.len() && pat.iter().zip(path).all(|(p, s)| *p == "*" || *p == s.as_str())
}

/// Find the descriptor of a concrete path split into segments (`profiles`, `dev`, `font_size`).
pub fn find_segments(path: &[String]) -> Option<&'static Key> {
    KEYS.iter().find(|k| seg_match(&k.segments(), path))
}

/// Find the descriptor of a path written `profiles.dev.font_size` or `profiles.*.font_size`.
/// Arrays are written `launch_menu[].name`. A profile name that contains a dot cannot be
/// represented in this text form (use [`find_segments`]).
pub fn find(path: &str) -> Option<&'static Key> {
    let segs: Vec<String> = path.split('.').map(str::to_string).collect();
    find_segments(&segs)
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    Unknown,
    Type,
    Range,
    Enum,
    Color,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub path: String,
    pub kind: IssueKind,
    pub message: String,
    /// "Did you mean ...?" for an unknown key.
    pub suggestion: Option<String>,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)?;
        if let Some(s) = &self.suggestion {
            write!(f, " (did you mean `{s}`?)")?;
        }
        Ok(())
    }
}


/// Best neighbouring key (same table) for an unknown key.
fn suggest(path: &[String]) -> Option<String> {
    let (last, parent) = path.split_last()?;
    // A misspelt key of the old `[appearance]` table: look for it among the keys that left it.
    if parent.len() == 1 && parent[0] == "appearance" {
        let old = crate::legacy::WINDOW_KEYS.iter().map(|(o, _)| *o).chain(crate::legacy::PROFILE_KEYS.iter().copied());
        return old
            .map(|k| (levenshtein(last, k), k))
            .filter(|(d, _)| *d <= (last.chars().count() / 3).max(1))
            .min_by_key(|(d, _)| *d)
            .and_then(|(_, k)| crate::legacy::new_path(&format!("appearance.{k}")));
    }
    let mut best: Option<(usize, &str)> = None;
    for k in KEYS {
        let segs = k.segments();
        let Some((kl, kp)) = segs.split_last() else { continue };
        if *kl == "*" || !seg_match(kp, parent) {
            continue;
        }
        let kl = kl.trim_end_matches("[]");
        let d = levenshtein(last, kl);
        if d <= (last.chars().count() / 3).max(1) && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, kl));
        }
    }
    best.map(|(_, s)| s.to_string())
}

fn check_value(key: &Key, path: &str, v: &termira_toml::Value, out: &mut Vec<Issue>) {
    let bad = |kind, message: String| Issue { path: path.to_string(), kind, message, suggestion: None };
    let num = match v {
        termira_toml::Value::Integer(i) => Some(*i as f64),
        termira_toml::Value::Float(f) => Some(*f),
        _ => None,
    };
    match key.kind {
        Kind::Bool => {
            if v.as_bool().is_none() {
                out.push(bad(IssueKind::Type, format!("expected a boolean, found {}", type_str(v))));
            }
        }
        Kind::Int => match v {
            termira_toml::Value::Integer(_) => {}
            _ => out.push(bad(IssueKind::Type, format!("expected an integer, found {}", type_str(v)))),
        },
        Kind::Float => {
            if num.is_none() {
                out.push(bad(IssueKind::Type, format!("expected a number, found {}", type_str(v))));
            }
        }
        Kind::Str => {
            if v.as_str().is_none() {
                out.push(bad(IssueKind::Type, format!("expected a string, found {}", type_str(v))));
            }
        }
        Kind::Enum(vals) => match v.as_str() {
            Some(s) if vals.contains(&s) => {}
            Some(s) => out.push(bad(IssueKind::Enum, format!("`{s}` is not one of {}", vals.join(", ")))),
            None => out.push(bad(IssueKind::Type, format!("expected a string, found {}", type_str(v)))),
        },
        Kind::StrList => match v.as_array() {
            Some(a) if a.iter().all(|x| x.as_str().is_some()) => {}
            _ => out.push(bad(IssueKind::Type, format!("expected a list of strings, found {}", type_str(v)))),
        },
        Kind::StrOrList => match (v.as_str(), v.as_array()) {
            (Some(_), _) => {}
            (_, Some(a)) if a.iter().all(|x| x.as_str().is_some()) => {}
            _ => out.push(bad(IssueKind::Type, format!("expected a string or a list of strings, found {}", type_str(v)))),
        },
        Kind::Color => match v.as_str() {
            Some(s) if Rgb::parse(s).is_some() => {}
            Some(s) => out.push(bad(IssueKind::Color, format!("`{s}` is not a colour, use #rrggbb"))),
            None => out.push(bad(IssueKind::Type, format!("expected a colour string, found {}", type_str(v)))),
        },
        Kind::ColorList => match v.as_array() {
            Some(a) if a.len() == 16 && a.iter().all(|x| x.as_str().is_some_and(|s| Rgb::parse(s).is_some())) => {}
            Some(a) => out.push(bad(IssueKind::Color, format!("expected 16 colours (#rrggbb), found {} entries", a.len()))),
            None => out.push(bad(IssueKind::Type, format!("expected a list of 16 colours, found {}", type_str(v)))),
        },
        Kind::Any => {}
    }
    if let (Some(n), true) = (num, matches!(key.kind, Kind::Int | Kind::Float)) {
        if key.min.is_some_and(|m| n < m) || key.max.is_some_and(|m| n > m) {
            let (lo, hi) = (key.min.map(|m| m.to_string()), key.max.map(|m| m.to_string()));
            out.push(bad(
                IssueKind::Range,
                format!("{n} is out of range ({}..{})", lo.unwrap_or_else(|| "-inf".into()), hi.unwrap_or_else(|| "+inf".into())),
            ));
        }
    }
}

fn walk(v: &termira_toml::Value, path: &mut Vec<String>, out: &mut Vec<Issue>) {
    let joined = |p: &[String]| p.join(".");
    if let termira_toml::Value::Table(t) = v {
        for (k, child) in t {
            path.push(k.to_string());
            // Arrays of tables are declared as `name[]` in the descriptor.
            let mut p2 = path.clone();
            if let Some(l) = p2.last_mut() {
                l.push_str("[]");
            }
            // An empty array, or an array of tables, is an array declared as `name[]` when there are keys
            // `name[].x` (or the key `name[]` itself) in the descriptor.
            let declared_array = KEYS.iter().any(|k| {
                let ks = k.segments();
                ks.len() >= p2.len() && seg_match(&ks[..p2.len()], &p2)
            });
            let is_table_array = declared_array && child.as_array().is_some_and(|a| a.iter().all(|e| e.as_table().is_some()));
            if is_table_array {
                if let Some(key) = find_segments(&p2) {
                    // Declared leaf (Any): do not descend.
                    let _ = key;
                } else {
                    for e in child.as_array().into_iter().flatten() {
                        let mut p3 = p2.clone();
                        walk_table_entry(e, &mut p3, out);
                    }
                }
            } else if let Some(key) = find_segments(path) {
                if !matches!(key.kind, Kind::Any) || !child.as_table().is_some() {
                    check_value(key, &joined(path), child, out);
                }
            } else if child.as_table().is_some() {
                walk(child, path, out);
            } else {
                out.push(Issue {
                    path: joined(path),
                    kind: IssueKind::Unknown,
                    message: "unknown key".into(),
                    suggestion: suggest(path),
                });
            }
            path.pop();
        }
    }
}

fn walk_table_entry(v: &termira_toml::Value, path: &mut Vec<String>, out: &mut Vec<Issue>) {
    walk(v, path, out);
}

/// Validate an already parsed TOML document against the descriptor.
/// Keys of a file written before format version 2 are checked at their new place (see [`crate::legacy`]).
pub fn validate_table(t: &termira_toml::Table) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut path = Vec::new();
    let mut t = t.clone();
    crate::legacy::relocate(&mut t);
    walk(&termira_toml::Value::Table(t), &mut path, &mut out);
    out
}

/// Validate a TOML text; a syntax error becomes a single [`Issue`].
pub fn validate_str(text: &str) -> Vec<Issue> {
    match crate::import::parse_table(text) {
        Ok(t) => validate_table(&t),
        Err(e) => vec![Issue { path: String::new(), kind: IssueKind::Type, message: e, suggestion: None }],
    }
}

// ---------------------------------------------------------------------------
// Inline help
// ---------------------------------------------------------------------------

fn describe(k: &Key, out: &mut String) {
    let _ = writeln!(out, "{}", k.path);
    let _ = write!(out, "  type: {}", k.kind.name());
    if k.required {
        let _ = write!(out, "  (required)");
    }
    let _ = writeln!(out);
    if !matches!(k.default, Lit::None) {
        let _ = writeln!(out, "  default: {}", k.default.display());
    }
    if let (Some(a), Some(b)) = (k.min, k.max) {
        let _ = writeln!(out, "  range: {a} .. {b}");
    }
    let _ = writeln!(out, "  {}", k.description);
}

/// Help for one key (a concrete path, or one with `*`).
pub fn help_for(path: &str) -> Option<String> {
    let k = find(path)?;
    let mut s = String::new();
    describe(k, &mut s);
    Some(s)
}

/// Full help, grouped by section.
pub fn help_text() -> String {
    let mut s = String::new();
    for (cat, keys) in by_category() {
        if keys.is_empty() {
            continue;
        }
        let _ = writeln!(s, "== {} ==", cat.title());
        for k in keys {
            describe(k, &mut s);
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests;
