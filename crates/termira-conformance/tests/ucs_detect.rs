//! Unicode conformance measured by the external tool `ucs-detect` (character widths, emoji, ZWJ, variation selectors…): it queries the
//! terminal with cursor-position reports. Test **ignored by default** (external Python tool, several minutes):
//!
//! `UCS_DETECT=/path/ucs-detect cargo test -p termira-conformance --test ucs_detect -- --ignored --nocapture`
//!
//! The result (JSON) is written to `$UCS_DETECT_OUT` (the temporary directory by default) and a summary is printed.

use std::sync::Arc;
use std::time::{Duration, Instant};
use termira_term::session::{Session, SessionOptions, ThemeColors};

#[test]
#[ignore = "external tool: set UCS_DETECT"]
fn ucs_detect_sur_le_terminal() {
    let Some(tool) = std::env::var_os("UCS_DETECT") else {
        eprintln!("[ucs-detect] skipped: UCS_DETECT is not set");
        return;
    };
    let out = std::env::var_os("UCS_DETECT_OUT").map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("ucs-detect.json"));
    let _ = std::fs::remove_file(&out);
    let limit = std::env::var("UCS_DETECT_LIMIT").unwrap_or_else(|_| "2000".into());
    let opts = SessionOptions {
        id: 1,
        argv: vec![tool, "--limit-codepoints".into(), limit.into(), "--limit-graphemes".into(), "500".into(), "--no-languages-test".into(), "--save-json".into(), out.clone().into_os_string()],
        cwd: None,
        env: vec![("TERM".into(), "xterm-256color".into())],
        cols: 120,
        rows: 40,
        cell_width: 8,
        cell_height: 16,
        scrollback: 2000,
        osc52_write: false,
        osc52_read: false,
        colors: ThemeColors::default(),
    };
    let s = Session::spawn(opts, Arc::new(|_| {})).expect("spawn");
    let t = Instant::now();
    while !s.is_exited() && t.elapsed() < Duration::from_secs(1500) {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(s.is_exited(), "ucs-detect did not exit; screen:\n{}", s.screen_text());
    let text = s.all_text(None);
    let tail: Vec<&str> = text.lines().rev().take(40).collect();
    eprintln!("{}", tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
    assert!(out.exists(), "no JSON result; screen:\n{text}");
    eprintln!("[ucs-detect] result: {}", out.display());
}
