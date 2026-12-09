//! `termira config ...` subcommands actually run against a temporary file.

use std::path::PathBuf;
use std::process::{Command, Output};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("termira-config-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(file: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_termira")).arg("--config").arg(file).arg("config").args(args).output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn validate_accepts_and_refuses() {
    let d = tmp("validate");
    let good = d.join("good.toml");
    std::fs::write(&good, "[appearance]\npadding = 4.0\n").unwrap();
    assert!(run(&good, &["validate"]).status.success());
    let bad = d.join("bad.toml");
    std::fs::write(&bad, "[profiles.default]\npaddin = 4\n").unwrap();
    let o = run(&bad, &["validate"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("did you mean `padding`"), "{}", text(&o.stderr));
    // A misspelt key of a file written before version 2 points to the new place.
    std::fs::write(&bad, "[appearance]\npaddin = 4\n").unwrap();
    assert!(text(&run(&bad, &["validate"]).stderr).contains("did you mean `profiles.*.padding`"));
    // a missing file is not an error: the defaults apply
    assert!(run(&d.join("absent.toml"), &["validate"]).status.success());
}

#[test]
fn set_keeps_comments_and_refuses_bad_values() {
    let d = tmp("set");
    let f = d.join("c.toml");
    std::fs::write(&f, "# my file\n[profiles.default]\npadding = 4.0   # margin\n").unwrap();
    assert!(run(&f, &["set", "profiles.default.color_mode", "dark"]).status.success());
    let after = std::fs::read_to_string(&f).unwrap();
    assert!(after.contains("# my file") && after.contains("# margin"), "{after}");
    assert!(after.contains("color_mode = \"dark\""), "{after}");
    // out-of-range value and unknown key: file unchanged
    for args in [["set", "profiles.default.padding", "99999"], ["set", "profils.default.padding", "3"], ["set", "appearance.padding", "3"]] {
        let o = run(&f, &args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), after);
    }
    assert!(text(&run(&f, &["set", "appearance.padding", "3"]).stderr).contains("moved to `profiles.*.padding`"));
}

#[test]
fn get_and_diff_report_the_effective_values() {
    let d = tmp("getdiff");
    let f = d.join("c.toml");
    // An old file: its `[appearance]` padding is read as the profile's.
    std::fs::write(&f, "[appearance]\npadding = 4.0\n").unwrap();
    assert_eq!(text(&run(&f, &["get", "profiles.default.padding"]).stdout).trim(), "4.0");
    assert!(!run(&f, &["get", "window.nope"]).status.success());
    assert!(text(&run(&f, &["get", "appearance.padding"]).stderr).contains("moved to `profiles.*.padding`"));
    let diff = text(&run(&f, &["diff"]).stdout);
    assert!(diff.contains("~ profiles.default.padding: 2.0 -> 4.0"), "{diff}");
}

#[test]
fn lists_and_paths() {
    let d = tmp("lists");
    let f = d.join("c.toml");
    assert_eq!(text(&run(&f, &["path"]).stdout).trim(), f.display().to_string());
    // init never overwrites; the lists read the written file
    assert!(run(&f, &["init"]).status.success());
    assert!(!run(&f, &["init"]).status.success());
    assert!(text(&run(&f, &["list-actions"]).stdout).contains("new-tab"));
    assert!(text(&run(&f, &["list-keys"]).stdout).contains("ctrl+shift+t"));
    assert!(text(&run(&f, &["list-themes"]).stdout).contains("default-dark"));
}

#[test]
fn import_reports_what_has_no_equivalent() {
    let d = tmp("import");
    let src = d.join("ghostty");
    std::fs::write(&src, "font-size = 14\nbogus-key = 1\n").unwrap();
    let o = run(&d.join("c.toml"), &["import", "ghostty", src.to_str().unwrap()]);
    assert!(o.status.success());
    assert!(text(&o.stderr).contains("bogus-key"), "{}", text(&o.stderr));
    assert!(text(&o.stdout).contains("[appearance]") || text(&o.stdout).contains("font"), "{}", text(&o.stdout));
}

/// `config set` understands `extends` and profiles: a profile is created then adjusted, and the file stays valid.
#[test]
fn set_can_create_and_tune_a_profile() {
    let d = tmp("profile");
    let f = d.join("c.toml");
    std::fs::write(&f, "# my file\n").unwrap();
    assert!(run(&f, &["set", "profiles.travail.extends", "default"]).status.success());
    assert!(run(&f, &["set", "profiles.travail.font_size", "14"]).status.success());
    assert!(run(&f, &["list-profiles"]).stdout.starts_with(b"default") || text(&run(&f, &["list-profiles"]).stdout).contains("travail"));
    assert_eq!(text(&run(&f, &["get", "profiles.travail.font_size"]).stdout).trim(), "14.0");
    assert!(std::fs::read_to_string(&f).unwrap().contains("# my file"));
    assert!(!d.join(".c.toml.candidat").exists(), "no leftover temporary file");
}
