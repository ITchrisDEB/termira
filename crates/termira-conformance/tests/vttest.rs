//! Walk through `vttest` (the classic VT100/VT220/xterm conformance suite) in a real session: pick a menu entry, advance screen by
//! screen with Enter, and print each screen's text so it can be read. Test **ignored by default** (external tool, human reading):
//!
//! `VTTEST=/usr/bin/vttest VTTEST_KEYS='1' cargo test -p termira-conformance --test vttest -- --ignored --nocapture`
//!
//! `VTTEST_KEYS`: keys sent, separated by spaces (`1` = menu 1; `<cr>` = Enter; `<esc>`). A screen is printed after each key.

use std::sync::Arc;
use std::time::Duration;
use termira_term::session::{Session, SessionOptions, ThemeColors};

#[test]
#[ignore = "external tool: set VTTEST"]
fn parcours_vttest() {
    let Some(tool) = std::env::var_os("VTTEST") else {
        eprintln!("[vttest] skipped: VTTEST is not set");
        return;
    };
    let keys = std::env::var("VTTEST_KEYS").unwrap_or_else(|_| "1".into());
    let opts = SessionOptions {
        id: 1,
        argv: vec![tool],
        cwd: std::env::var_os("VTTEST_CWD").map(Into::into),
        env: vec![("TERM".into(), "xterm-256color".into())],
        cols: 80,
        rows: 24,
        cell_width: 8,
        cell_height: 16,
        scrollback: 100,
        osc52_write: false,
        osc52_read: false,
        colors: ThemeColors::default(),
    };
    let s = Session::spawn(opts, Arc::new(|_| {})).expect("spawn");
    std::thread::sleep(Duration::from_millis(std::env::var("VTTEST_WAIT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(800)));
    println!("===== initial screen =====\n{}", s.screen_text());
    for k in keys.split_whitespace() {
        let bytes: &[u8] = match k {
            "<cr>" => b"\r",
            "<esc>" => b"\x1b",
            other => other.as_bytes(),
        };
        s.write(bytes);
        if k != "<cr>" {
            s.write(b"\r");
        }
        std::thread::sleep(Duration::from_millis(std::env::var("VTTEST_KEY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(900)));
        println!("===== after \"{k}\" =====\n{}", s.screen_text());
    }
    s.write(b"\x03");
}
