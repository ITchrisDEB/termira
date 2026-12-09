//! Versioned migrations: chain, backup, stable defaults.

use std::path::{Path, PathBuf};

use termira_config::migrate::{
    backup_path, detect_version, load_file, load_str, migrate_file, migrate_text, migrate_text_with, migrate_with, split_meta, Migration,
    CURRENT_VERSION, MIGRATIONS,
};
use termira_config::Config;

fn fixture(sub: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(sub)
}

fn read(sub: &str) -> String {
    std::fs::read_to_string(fixture(sub)).unwrap()
}

/// Temporary directory private to one test.
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("termira-migrate-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn table(s: &str) -> termira_toml::Table {
    parse_table(s)
}

// --- Chain -----------------------------------------------------------------

#[test]
fn chain_is_consecutive_from_zero_to_current() {
    for (i, m) in MIGRATIONS.iter().enumerate() {
        assert_eq!(m.from as usize, i, "migration {i} must start at version {i}");
        assert!(!m.description.is_empty());
    }
    assert_eq!(MIGRATIONS.len() as u32, CURRENT_VERSION);
}

#[test]
fn detect_version_cases() {
    assert_eq!(detect_version(&table("")).unwrap(), 0);
    assert_eq!(detect_version(&table("version = 3")).unwrap(), 3);
    assert!(detect_version(&table("version = -1")).is_err());
    assert!(detect_version(&table("version = \"1\"")).is_err());
    assert!(detect_version(&table("version = 1.5")).is_err());
    assert!(detect_version(&table("version = 99999999999")).is_err());
}

#[test]
fn v0_to_v1_listifies_bindings_and_stamps() {
    let mut t = table(&read("migrate/v0.toml"));
    let r = migrate_with(&mut t, MIGRATIONS, 1).unwrap();
    assert_eq!((r.from, r.to), (0, 1));
    assert_eq!(t["version"].as_integer(), Some(1));
    assert_eq!(t["keybindings"]["copy"].as_array().unwrap().len(), 1);
    assert_eq!(t["keybindings"]["paste"].as_array().unwrap().len(), 2);
    assert_eq!(t["key_tables"]["resize"]["resize-left"].as_array().unwrap()[0].as_str(), Some("h"));
    assert_eq!(r.notes.len(), 2);
    assert_eq!(r.steps.len(), 1);
}

#[test]
fn migrated_v0_loads_as_a_config() {
    let l = load_str(&read("migrate/v0.toml")).unwrap();
    assert_eq!(l.version, 2);
    assert_eq!(l.config.profiles["default"].dark_theme, "dracula");
    assert_eq!(l.config.keybindings["copy"], vec!["ctrl+shift+c"]);
    assert_eq!(l.config.profiles["default"].font_size, 13.0);
    assert!(l.migration.is_some());
}

#[test]
fn current_version_is_untouched() {
    let text = "version = 2\ndefault_profile = \"default\"\n";
    let (out, r) = migrate_text(text).unwrap();
    assert_eq!(out, text);
    assert!(!r.changed());
    assert!(load_str(text).unwrap().migration.is_none());
}

#[test]
fn future_version_is_refused() {
    let e = migrate_text(&read("migrate/future.toml")).unwrap_err();
    assert!(e.contains("newer"), "{e}");
    assert!(load_str(&read("migrate/future.toml")).is_err());
}

#[test]
fn migration_is_idempotent() {
    let (once, _) = migrate_text(&read("migrate/v0.toml")).unwrap();
    let (twice, r) = migrate_text(&once).unwrap();
    assert_eq!(once, twice);
    assert!(!r.changed());
}

#[test]
fn stamp_only_migration_preserves_comments() {
    let src = read("migrate/v0-stamp-only.toml");
    let (out, r) = migrate_text_with(&src, MIGRATIONS, 1).unwrap();
    assert!(r.changed());
    assert!(out.contains("# Header comment kept"));
    assert!(out.contains("# section comment"));
    assert!(out.contains("# end-of-line comment"));
    assert!(out.contains("version = 1"));
    // `version` is placed before the first table.
    assert!(out.find("version = 1").unwrap() < out.find("[appearance]").unwrap());
    // The meaningful content is identical.
    let mut a = table(&src);
    a.insert("version", termira_toml::Value::Integer(1));
    assert_eq!(table(&out), a);
}

#[test]
fn stamp_replaces_existing_version_line() {
    let chain = [Migration { from: 3, description: "noop", apply: |_, _| {} }];
    let (out, _) = migrate_text_with("# c\nversion = 3\nx = 1\n", &chain, 4).unwrap();
    assert!(out.contains("version = 4"));
    assert!(!out.contains("version = 3"));
    assert!(out.contains("# c"));
}

#[test]
fn stamp_on_empty_text() {
    let (out, r) = migrate_text("").unwrap();
    assert!(r.changed());
    assert_eq!(table(&out)["version"].as_integer(), Some(2));
}

#[test]
fn real_change_rewrites_the_table() {
    let (out, _) = migrate_text(&read("migrate/v0.toml")).unwrap();
    // Only the changed keys are rewritten: the comments stay.
    assert!(table(&out).contains_key("version"));
    assert!(out.contains("# My configuration"), "{out}");
    assert!(!out.contains("[appearance]"), "{out}");
    assert_eq!(table(&out)["profiles"]["default"]["dark_theme"].as_str(), Some("dracula"));
}

// --- Synthetic chain N -> N+1 -> N+2 ---------------------------------------

fn step_a(t: &mut termira_toml::Table, notes: &mut Vec<String>) {
    if let Some(v) = t.remove("old_name") {
        t.insert("new_name", v);
        notes.push("old_name renamed".into());
    }
}
fn step_b(t: &mut termira_toml::Table, _: &mut Vec<String>) {
    if let Some(termira_toml::Value::Integer(n)) = t.get("size").cloned() {
        t.insert("size", termira_toml::Value::Float(n as f64));
    }
}
fn step_c(t: &mut termira_toml::Table, _: &mut Vec<String>) {
    t.insert("added", termira_toml::Value::Boolean(true));
}

const CHAIN: &[Migration] = &[
    Migration { from: 0, description: "rename", apply: step_a },
    Migration { from: 1, description: "float", apply: step_b },
    Migration { from: 2, description: "add", apply: step_c },
];

#[test]
fn synthetic_chain_runs_every_step_in_order() {
    let mut t = table("old_name = \"x\"\nsize = 3\n");
    let r = migrate_with(&mut t, CHAIN, 3).unwrap();
    assert_eq!((r.from, r.to), (0, 3));
    assert_eq!(r.steps.len(), 3);
    assert_eq!(t["new_name"].as_str(), Some("x"));
    assert!(t["size"].as_float().is_some());
    assert_eq!(t["added"].as_bool(), Some(true));
    assert_eq!(t["version"].as_integer(), Some(3));
    assert!(r.steps[0].starts_with("v0 -> v1"));
    assert!(r.steps[2].starts_with("v2 -> v3"));
}

#[test]
fn synthetic_chain_starting_midway() {
    let mut t = table("version = 2\nsize = 3\n");
    let r = migrate_with(&mut t, CHAIN, 3).unwrap();
    assert_eq!(r.steps.len(), 1);
    assert!(t["size"].as_integer().is_some(), "step 1->2 must not be re-run");
    assert_eq!(t["added"].as_bool(), Some(true));
}

#[test]
fn synthetic_chain_partial_target() {
    let mut t = table("old_name = \"x\"\n");
    migrate_with(&mut t, CHAIN, 1).unwrap();
    assert!(!t.contains_key("added"));
    assert_eq!(t["version"].as_integer(), Some(1));
}

#[test]
fn missing_step_is_an_error() {
    let mut t = table("version = 5\n");
    assert!(migrate_with(&mut t, CHAIN, 7).unwrap_err().contains("no migration from version 5"));
}

#[test]
fn newer_than_target_is_an_error() {
    let mut t = table("version = 9\n");
    assert!(migrate_with(&mut t, CHAIN, 3).unwrap_err().contains("newer"));
}

#[test]
fn migration_leaves_unrelated_keys_alone() {
    let mut t = table("old_name = 1\nkeep = \"me\"\n[sub]\na = 1\n");
    migrate_with(&mut t, CHAIN, 3).unwrap();
    assert_eq!(t["keep"].as_str(), Some("me"));
    assert_eq!(t["sub"]["a"].as_integer(), Some(1));
}

// --- Files: backup and atomic write ----------------------------------------

#[test]
fn migrate_file_makes_backup_then_rewrites() {
    let d = tmp("backup");
    let p = d.join("config.toml");
    let original = read("migrate/v0.toml");
    std::fs::write(&p, &original).unwrap();
    let r = migrate_file(&p).unwrap().expect("migration needed");
    let bak = r.backup.clone().unwrap();
    assert_eq!(bak, d.join("config.toml.bak-v0"));
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), original, "the backup must be byte-identical");
    let now = std::fs::read_to_string(&p).unwrap();
    assert_ne!(now, original);
    assert_eq!(detect_version(&table(&now)).unwrap(), 2);
    // No temporary file remains.
    let leftovers: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(leftovers.len(), 2, "{leftovers:?}");
}

#[test]
fn migrate_file_second_run_is_a_noop() {
    let d = tmp("noop");
    let p = d.join("config.toml");
    std::fs::write(&p, read("migrate/v0.toml")).unwrap();
    assert!(migrate_file(&p).unwrap().is_some());
    let after = std::fs::read_to_string(&p).unwrap();
    assert!(migrate_file(&p).unwrap().is_none());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), after);
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "no second backup");
}

#[test]
fn backups_never_overwrite_each_other() {
    let d = tmp("multi");
    let p = d.join("config.toml");
    std::fs::write(d.join("config.toml.bak-v0"), "older backup").unwrap();
    std::fs::write(&p, read("migrate/v0.toml")).unwrap();
    let r = migrate_file(&p).unwrap().unwrap();
    assert_eq!(r.backup.unwrap(), d.join("config.toml.bak-v0-1"));
    assert_eq!(std::fs::read_to_string(d.join("config.toml.bak-v0")).unwrap(), "older backup");
}

#[test]
fn backup_path_numbering() {
    let d = tmp("numbering");
    let p = d.join("c.toml");
    assert_eq!(backup_path(&p, 2), d.join("c.toml.bak-v2"));
    std::fs::write(d.join("c.toml.bak-v2"), "").unwrap();
    std::fs::write(d.join("c.toml.bak-v2-1"), "").unwrap();
    assert_eq!(backup_path(&p, 2), d.join("c.toml.bak-v2-2"));
}

#[test]
fn future_file_is_never_modified() {
    let d = tmp("future");
    let p = d.join("config.toml");
    let src = read("migrate/future.toml");
    std::fs::write(&p, &src).unwrap();
    assert!(migrate_file(&p).is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), src);
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no backup, no temporary file");
}

#[test]
fn invalid_toml_is_never_modified() {
    let d = tmp("invalid");
    let p = d.join("config.toml");
    std::fs::write(&p, "this = is = not toml").unwrap();
    assert!(migrate_file(&p).is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "this = is = not toml");
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
}

#[test]
fn missing_file_is_an_io_error() {
    let d = tmp("missing");
    assert!(matches!(migrate_file(&d.join("nope.toml")), Err(termira_config::ConfigError::Io(..))));
}

#[test]
fn moved_keys_keep_their_end_of_line_comments() {
    let src = "# mine\n[appearance]\npadding = 2.0   # margin\nwindow_width = 900 # px\ndark_theme = \"nord\" # \"#\" in a string\n[profiles.default]\nfont_size = 12.0\n[profiles.work]\npadding = 9.0 # own\n";
    let (out, _) = migrate_text(src).unwrap();
    assert!(out.contains("# px\nwidth = 900\n"), "{out}");
    assert!(out.contains("# margin\npadding = 2.0\n"), "{out}");
    assert!(out.contains("padding = 9.0 # own"), "the profile's own line is untouched: {out}");
    assert!(out.contains("# \"#\" in a string\ndark_theme"), "{out}");
    assert_eq!(table(&out)["profiles"]["work"]["dark_theme"].as_str(), Some("nord"));
}

#[test]
fn stamp_only_file_keeps_comments_on_disk() {
    let d = tmp("stamp");
    let p = d.join("config.toml");
    std::fs::write(&p, read("migrate/v0-stamp-only.toml")).unwrap();
    migrate_file(&p).unwrap().unwrap();
    let out = std::fs::read_to_string(&p).unwrap();
    assert!(out.contains("# Header comment kept"), "{out}");
    assert_eq!(table(&out)["profiles"]["default"]["padding"].as_float(), Some(4.0), "{out}");
}

#[test]
fn load_file_migrates_and_loads_with_dropins() {
    let d = tmp("load");
    let p = d.join("config.toml");
    std::fs::write(&p, read("migrate/v0.toml")).unwrap();
    std::fs::create_dir_all(d.join("profiles")).unwrap();
    std::fs::write(d.join("profiles/ops.toml"), "# ops profile\ntheme = \"nord\"\nfont_size = 9.0\n").unwrap();
    let l = load_file(&p).unwrap();
    assert_eq!(l.version, 2);
    assert!(l.migration.as_ref().unwrap().backup.is_some());
    assert_eq!(l.config.profiles["ops"].font_size, 9.0);
    // Its own `theme` becomes both themes (it wins over the old global one); the file keeps its opening comment.
    assert_eq!(l.config.profiles["ops"].dark_theme, "nord");
    let ops = std::fs::read_to_string(d.join("profiles/ops.toml")).unwrap();
    assert!(ops.starts_with("# ops profile\n") && ops.contains("light_theme = \"nord\"") && !ops.contains("\ntheme"), "{ops}");
    assert!(d.join("profiles/ops.toml.bak-v0").exists());
    assert_eq!(l.config.keybindings["copy"], vec!["ctrl+shift+c"]);
}

#[test]
fn load_file_with_auto_profiles() {
    let l = load_file(&fixture("auto_profile/rules.toml")).unwrap();
    assert_eq!(l.auto_profiles.len(), 4);
    assert_eq!(l.auto_profiles[0].name.as_deref(), Some("prod-ssh"));
    assert!(l.migration.is_none());
}

#[test]
fn split_meta_removes_version_and_rules() {
    let (rest, v, rules) = split_meta(table("version = 1\ndefault_profile = \"default\"\n[[auto_profile]]\nhost = \"a\"\nprofile = \"default\"\n")).unwrap();
    assert_eq!(v, 1);
    assert_eq!(rules.len(), 1);
    assert!(!rest.contains_key("version") && !rest.contains_key("auto_profile"));
    assert!(split_meta(table("[[auto_profile]]\nbogus = 1\n")).is_err());
}

#[test]
fn config_still_rejects_version_itself() {
    // `Config` does not know `version`: only this module's loader removes it.
    assert!(Config::parse("version = 1\n").is_err());
    assert!(load_str("version = 1\n").is_ok());
}

// --- Stable defaults -------------------------------------------------------

#[test]
fn defaults_are_frozen_by_the_golden_file() {
    let path = fixture("defaults_v2.toml");
    let current = Config::default().to_toml();
    if std::env::var_os("TERMIRA_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &current).unwrap();
    }
    let golden = std::fs::read_to_string(&path).expect("golden file");
    assert_eq!(
        current, golden,
        "the default configuration changed: write a migration (or consciously refresh defaults_v2.toml with TERMIRA_UPDATE_GOLDEN=1)"
    );
}

/// FNV-1a 64 of the golden file: stable, no dependency.
fn golden_checksum(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[test]
fn release_notes_announce_the_current_defaults() {
    // Refreshing `defaults_v2.toml` changes its checksum; `docs/RELEASE_NOTES.md` must then cite the new one,
    // which forces the author to open the "Default value changes" section and describe the change.
    let notes = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/RELEASE_NOTES.md")).expect("release notes");
    assert!(notes.contains("### Default value changes"), "section `Default value changes` missing");
    let sum = golden_checksum(&read("defaults_v2.toml"));
    assert!(
        notes.contains(&format!("Defaults checksum: `{sum}`")),
        "defaults_v2.toml changed: describe the change under `Default value changes` in docs/RELEASE_NOTES.md, then set the line `Defaults checksum: `{sum}``"
    );
}

#[test]
fn golden_file_parses_back_to_the_defaults() {
    let c = Config::parse(&read("defaults_v2.toml")).unwrap();
    assert_eq!(c, Config::default());
}

#[test]
fn empty_file_equals_defaults() {
    assert_eq!(load_str("").unwrap().config, Config::default());
}

#[test]
fn bundled_example_config_loads_through_the_versioned_loader() {
    let l = load_str(termira_config::EXAMPLE_CONFIG).unwrap();
    assert_eq!(l.version, CURRENT_VERSION);
}

/// Parse a TOML document into a table (test helper).
fn parse_table(text: &str) -> termira_toml::Table {
    match termira_toml::parse(text).expect("valid TOML") {
        termira_toml::Value::Table(t) => t,
        other => panic!("table attendue, obtenu {other:?}"),
    }
}
