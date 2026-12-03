//! Synchronized output (mode 2026) end to end: a real shell in a PTY, through `Session`.
//!
//! The children are small `sh -c` processes; the time windows are wide (the terminal's timeout
//! is 150 ms) so the tests stay stable on a loaded machine.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use termira_term::session::{Session, SessionOptions, Sink, ThemeColors};

fn spawn(cmd: &str) -> Session {
    let sink: Sink = Arc::new(|_| {});
    let _ = Mutex::new(());
    Session::spawn(
        SessionOptions {
            id: 1,
            argv: vec!["sh".into(), "-c".into(), cmd.into()],
            cwd: None,
            env: vec![("TERM".into(), "xterm-256color".into())],
            cols: 60,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
            scrollback: 100,
            osc52_write: false,
            osc52_read: false,
            colors: ThemeColors::default(),
        },
        sink,
    )
    .unwrap()
}

/// Polls the screen every millisecond for `dur`; returns the distinct states and
/// the instant (since `t0`) when `needle` first appeared.
fn observe(s: &Session, t0: Instant, dur: Duration, needle: &str) -> (Vec<String>, Option<Duration>) {
    let mut seen: Vec<String> = Vec::new();
    let mut first = None;
    while t0.elapsed() < dur {
        let txt = s.screen_text();
        if first.is_none() && txt.contains(needle) {
            first = Some(t0.elapsed());
        }
        if seen.last() != Some(&txt) {
            seen.push(txt);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    (seen, first)
}

#[test]
fn le_contenu_retenu_apparait_d_un_bloc_a_l_esu() {
    let t0 = Instant::now();
    let s = spawn("printf '\\033[?2026hAAA'; sleep 0.05; printf 'BBB\\033[?2026l'; sleep 1");
    let (seen, first) = observe(&s, t0, Duration::from_millis(900), "AAABBB");
    assert!(first.is_some(), "AAABBB never displayed: {seen:?}");
    for txt in &seen {
        assert!(!txt.contains("AAA") || txt.contains("AAABBB"), "partial state visible: {txt:?}");
    }
}

#[test]
fn le_delai_de_150_ms_vide_le_tampon() {
    let t0 = Instant::now();
    let s = spawn("printf '\\033[?2026hCCC'; sleep 3");
    let (_, first) = observe(&s, t0, Duration::from_millis(1500), "CCC");
    let first = first.expect("CCC never displayed despite the timeout");
    // The BSU arrives after startup: the display cannot precede 150 ms from `t0`.
    assert!(first >= Duration::from_millis(140), "displayed too early: {first:?}");
}

#[test]
fn le_delai_s_applique_meme_si_des_donnees_continuent_d_arriver() {
    let t0 = Instant::now();
    let s = spawn("printf '\\033[?2026hDDD'; i=0; while [ $i -lt 100 ]; do printf x; sleep 0.02; i=$((i+1)); done");
    let (_, first) = observe(&s, t0, Duration::from_millis(1200), "DDD");
    let first = first.expect("DDD never displayed");
    assert!(first < Duration::from_millis(1000), "flushed too late: {first:?}");
}
