//! Versioned migrations of the configuration file.
//!
//! The file carries a root field `version` (an integer). When absent, it is 0: a file written before
//! versioning was introduced. Each migration `N -> N+1` is a pure function on the
//! TOML table; the full chain is applied in sequence up to [`CURRENT_VERSION`].
//!
//! Guarantees:
//! * a file newer than the program is NEVER modified (explicit error);
//! * before any rewrite, the original file is copied to `NAME.bak-vN[-k]` and the copy is
//!   checked; if the backup fails, nothing is written;
//! * the write is atomic (temporary file then rename);
//! * when the migration only changes the version number, the file is modified
//!   textually and its comments are kept;
//! * default values are frozen by a golden test (`tests/fixtures/defaults_v1.toml`):
//!   changing a default requires writing a migration or updating that file on purpose.

use std::path::{Path, PathBuf};

use termira_toml::{FromToml, Table, Value};

use crate::schema::auto_profile::{parse_rules, AutoProfile};
use crate::{layered, Config, ConfigError};

/// Format version written by this program.
pub const CURRENT_VERSION: u32 = 1;

/// One migration step from `from` to `from + 1`.
pub struct Migration {
    pub from: u32,
    pub description: &'static str,
    /// Transform the table; append readable remarks to `notes`.
    pub apply: fn(&mut Table, &mut Vec<String>),
}

/// Official chain. The `from` values must be consecutive starting at 0 (tested).
pub const MIGRATIONS: &[Migration] = &[Migration {
    from: 0,
    description: "introduce `version`; single-string key bindings become lists",
    apply: v0_to_v1,
}];

fn v0_to_v1(t: &mut Table, notes: &mut Vec<String>) {
    fn listify(t: &mut Table, what: &str, notes: &mut Vec<String>) {
        let keys: Vec<String> = t.keys().map(str::to_string).collect();
        for k in keys {
            if let Some(Value::String(s)) = t.get(&k) {
                let list = Value::Array(vec![Value::String(s.clone())]);
                t.insert(k.clone(), list);
                notes.push(format!("{what}.{k}: string turned into a list"));
            }
        }
    }
    if let Some(Value::Table(kb)) = t.get_mut("keybindings") {
        listify(kb, "keybindings", notes);
    }
    if let Some(Value::Table(tables)) = t.get_mut("key_tables") {
        let names: Vec<String> = tables.keys().map(str::to_string).collect();
        for n in names {
            if let Some(Value::Table(inner)) = tables.get_mut(&n) {
                listify(inner, &format!("key_tables.{n}"), notes);
            }
        }
    }
}

/// What happened during a migration.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MigrationReport {
    pub from: u32,
    pub to: u32,
    /// One line per step applied.
    pub steps: Vec<String>,
    /// Detailed remarks emitted by the steps.
    pub notes: Vec<String>,
    /// Backup file created (file migration only).
    pub backup: Option<PathBuf>,
}

impl MigrationReport {
    pub fn changed(&self) -> bool {
        self.from != self.to
    }
}

/// Read `version`; absent = 0.
pub fn detect_version(t: &Table) -> Result<u32, String> {
    match t.get("version") {
        None => Ok(0),
        Some(Value::Integer(n)) if *n >= 0 && *n <= u32::MAX as i64 => Ok(*n as u32),
        Some(other) => Err(format!("`version` must be a non-negative integer, got {other}")),
    }
}

/// Apply the chain `chain` up to `target` (testable variant of [`migrate_table`]).
pub fn migrate_with(t: &mut Table, chain: &[Migration], target: u32) -> Result<MigrationReport, String> {
    let from = detect_version(t)?;
    if from > target {
        return Err(format!("configuration version {from} is newer than the supported version {target}: upgrade termira"));
    }
    let mut report = MigrationReport { from, to: from, ..Default::default() };
    let mut v = from;
    while v < target {
        let step = chain.iter().find(|m| m.from == v).ok_or_else(|| format!("no migration from version {v}"))?;
        (step.apply)(t, &mut report.notes);
        report.steps.push(format!("v{} -> v{}: {}", v, v + 1, step.description));
        v += 1;
        t.insert("version", Value::Integer(v as i64));
    }
    report.to = v;
    Ok(report)
}

/// Migrate a table to [`CURRENT_VERSION`].
pub fn migrate_table(t: &mut Table) -> Result<MigrationReport, String> {
    migrate_with(t, MIGRATIONS, CURRENT_VERSION)
}

/// Migrate a TOML text. Returns the resulting text (unchanged when already up to date).
pub fn migrate_text(text: &str) -> Result<(String, MigrationReport), String> {
    migrate_text_with(text, MIGRATIONS, CURRENT_VERSION)
}

pub fn migrate_text_with(text: &str, chain: &[Migration], target: u32) -> Result<(String, MigrationReport), String> {
    let original: Table = crate::import::parse_table(text)?;
    let mut t = original.clone();
    let report = migrate_with(&mut t, chain, target)?;
    if !report.changed() {
        return Ok((text.to_string(), report));
    }
    // Only the version number changed: textual insertion, comments preserved.
    let mut without = t.clone();
    without.remove("version");
    let mut orig_without = original.clone();
    orig_without.remove("version");
    if without == orig_without {
        return Ok((stamp_version(text, target), report));
    }
    let out = termira_toml::to_string(&Value::Table(t));
    Ok((out, report))
}

/// Write (or replace) `version = N` at the top of the text, before any table.
fn stamp_version(text: &str, v: u32) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut in_table = false;
    for l in lines.iter_mut() {
        let t = l.trim_start();
        if t.starts_with('[') {
            in_table = true;
        }
        if !in_table && t.starts_with("version") && t[7..].trim_start().starts_with('=') {
            *l = format!("version = {v}");
            return join_lines(&lines, text);
        }
    }
    // After the optional header comment block.
    let head = lines.iter().take_while(|l| l.trim_start().starts_with('#')).count();
    lines.insert(head, format!("version = {v}"));
    if lines.get(head + 1).is_some_and(|l| !l.trim().is_empty()) {
        lines.insert(head + 1, String::new());
    }
    join_lines(&lines, text)
}

fn join_lines(lines: &[String], original: &str) -> String {
    let mut s = lines.join("\n");
    if original.ends_with('\n') || original.is_empty() {
        s.push('\n');
    }
    s
}

/// Free backup path: `config.toml.bak-v0`, then `.bak-v0-1`, ...
pub fn backup_path(path: &Path, from: u32) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "config.toml".into());
    let mut n = 0u32;
    loop {
        let suffix = if n == 0 { format!("bak-v{from}") } else { format!("bak-v{from}-{n}") };
        let p = path.with_file_name(format!("{name}.{suffix}"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Migrate the file in place: checked backup, then atomic write.
/// `Ok(None)`: already up to date, nothing was touched.
pub fn migrate_file(path: &Path) -> Result<Option<MigrationReport>, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|e| ConfigError::Io(path.to_path_buf(), e))?;
    let (out, mut report) = migrate_text(&text).map_err(|e| ConfigError::Invalid(format!("{}: {e}", path.display())))?;
    if !report.changed() {
        return Ok(None);
    }
    let bak = backup_path(path, report.from);
    std::fs::copy(path, &bak).map_err(|e| ConfigError::Io(bak.clone(), e))?;
    let copied = std::fs::read_to_string(&bak).map_err(|e| ConfigError::Io(bak.clone(), e))?;
    if copied != text {
        return Err(ConfigError::Invalid(format!("backup {} does not match the original, nothing written", bak.display())));
    }
    let tmp = path.with_file_name(format!(
        ".{}.tmp{}",
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        std::process::id()
    ));
    std::fs::write(&tmp, &out).map_err(|e| ConfigError::Io(tmp.clone(), e))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(ConfigError::Io(path.to_path_buf(), e));
    }
    report.backup = Some(bak);
    Ok(Some(report))
}

/// Configuration loaded with its metadata.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub config: Config,
    /// `[[auto_profile]]` rules (see [`crate::schema::auto_profile`]).
    pub auto_profiles: Vec<AutoProfile>,
    pub version: u32,
    /// Migration performed during this load, if any.
    pub migration: Option<MigrationReport>,
}

/// Split the meta-level keys (`version`, `auto_profile`) from the rest, which [`Config`] accepts.
pub fn split_meta(mut t: Table) -> Result<(Table, u32, Vec<AutoProfile>), ConfigError> {
    let version = detect_version(&t).map_err(ConfigError::Invalid)?;
    t.remove("version");
    let rules = match t.remove("auto_profile") {
        Some(v) => parse_rules(&v).map_err(|e| ConfigError::Invalid(format!("auto_profile: {e}")))?,
        None => vec![],
    };
    Ok((t, version, rules))
}

/// Load a configuration from an already merged text: migrate, split the meta, deserialise.
pub fn load_str(text: &str) -> Result<Loaded, ConfigError> {
    let mut t: Table = crate::import::parse_table(text).map_err(ConfigError::Invalid)?;
    let report = migrate_table(&mut t).map_err(ConfigError::Invalid)?;
    finish(t, report.changed().then_some(report))
}

fn finish(t: Table, migration: Option<MigrationReport>) -> Result<Loaded, ConfigError> {
    let (rest, version, auto_profiles) = split_meta(t)?;
    let version = migration.as_ref().map(|m| m.to).unwrap_or(version);
    let mut config = Config::from_toml(&Value::Table(rest)).map_err(|e| ConfigError::Parse(PathBuf::from("<config>"), Box::new(termira_toml::LoadError::Decode(e))))?;
    if !config.profiles.contains_key("default") {
        config.profiles.insert("default".into(), Default::default());
    }
    config.validate()?;
    crate::schema::auto_profile::validate_rules(&config, &auto_profiles).map_err(ConfigError::Invalid)?;
    Ok(Loaded { config, auto_profiles, version, migration })
}

/// Load the main file and its drop-ins after migrating it (with a backup).
pub fn load_file(path: &Path) -> Result<Loaded, ConfigError> {
    let migration = migrate_file(path)?;
    let table = layered::load_table(path)?;
    finish(table, migration)
}
