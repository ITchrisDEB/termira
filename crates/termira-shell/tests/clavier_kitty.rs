//! Kitty keyboard: each shell receives keys encoded the way the application does (according to the keyboard-protocol flags the shell
//! itself enabled), and must use them normally. Copy of the `pty_multi.rs` harness.
//! (former description) Real multi-shell tests: for each shell found on PATH (bash, zsh, fish, nushell, elvish, xonsh), a real PTY (`termira_term::Session`)
//! with the injection plan: we type a `cd`, then a witness command, and check the OSC 133 mark cycle (A, C, D, A), OSC 7, and the command
//! line carried by the C mark (`cmdline_url`). A missing shell is reported as "skipped" and the test passes: the CI installs them all. Complements `pty.rs` (bash, zsh, fish with a user rc) for the other four shells.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use termira_shell::{prepare_with, ShellIntegrationConfig};
use termira_term::session::{Session, SessionOptions, ThemeColors};

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
}

fn os(s: &str) -> OsString {
    s.into()
}

fn wait_for(deadline: Duration, mut f: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < deadline {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn marks(s: &Session) -> (String, Vec<Option<i32>>) {
    let t = s.term();
    (t.marks.iter().map(|m| m.kind as char).collect(), t.marks.iter().filter(|m| m.kind == b'D').map(|m| m.exit).collect())
}

/// Fake HOME with a minimal rc per shell (short, fixed prompt, no banner).
fn fake_home(tag: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let h = std::env::temp_dir().join(format!("termira-multi-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&h);
    for d in [".config/fish", ".config/nushell", ".config/elvish", ".config/xonsh"] {
        std::fs::create_dir_all(h.join(d)).unwrap();
    }
    let w = |rel: &str, c: &str| std::fs::write(h.join(rel), c).unwrap();
    w(".bashrc", "PS1='bp> '\n");
    w(".zshrc", "PROMPT='zp> '\n");
    w(".config/fish/config.fish", "function fish_prompt; echo -n 'fp> '; end\n");
    w(".config/nushell/env.nu", "\n");
    w(".config/nushell/config.nu", "$env.config.show_banner = false\n");
    // elvish has no automatic loading: the line `use termira` must be in rc.elv (partial injection, documented).
    w(".config/elvish/rc.elv", "if (eq $E:TERM_PROGRAM termira) { use termira }\nset edit:prompt = { put 'ep> ' }\nset edit:rprompt = { put '' }\n");
    w(".xonshrc", "$PROMPT = 'xp> '\n$RIGHT_PROMPT = ''\n$XONSH_SHOW_TRACEBACK = False\n");
    h
}


fn tape(s: &Session, text: &str) {
    use termira_term::input::{encode_key, Key, Mods};
    for ch in text.chars() {
        let mode = *s.term().mode();
        if let Some(b) = encode_key(&Key::Text(ch.to_string()), Mods::default(), mode) {
            s.write(&b);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn touche(s: &Session, n: termira_term::input::Named) {
    use termira_term::input::{encode_key, Key, Mods};
    let mode = *s.term().mode();
    if let Some(b) = encode_key(&Key::Named(n), Mods::default(), mode) {
        s.write(&b);
    }
    std::thread::sleep(Duration::from_millis(60));
}

fn cas_clavier(bin: &str) {
    use termira_term::input::Named;
    use termira_term::term::TermMode;
    let Some(path) = which(bin) else {
        eprintln!("[{bin}] skipped: shell missing");
        return;
    };
    let home = fake_home(&format!("kb-{bin}"));
    let env = vec![(os("HOME"), home.clone().into()), (os("XDG_CONFIG_HOME"), home.join(".config").into())];
    let plan = prepare_with(&ShellIntegrationConfig::default(), path.as_os_str(), &[], &env);
    let sink: termira_term::session::Sink = Arc::new(|_| {});
    let opts = SessionOptions { id: 1, argv: plan.argv.clone(), cwd: Some(home.clone()), env: plan.env.clone(), cols: 100, rows: 30, cell_width: 8, cell_height: 16, scrollback: 1000, osc52_write: false, osc52_read: false, colors: ThemeColors::default() };
    let s = Session::spawn(opts, sink).expect("spawn");
    assert!(wait_for(Duration::from_secs(30), || marks(&s).0.contains('A')), "no first prompt; screen:\n{}", s.screen_text());
    std::thread::sleep(Duration::from_millis(800));
    let kitty = s.term().mode().intersects(TermMode::KITTY_KEYBOARD_PROTOCOL);
    // "echo abcX", backspace, Enter: the shell must display "abc" (so it understands the text, Backspace, and Enter).
    tape(&s, "echo abcX");
    touche(&s, Named::Backspace);
    touche(&s, Named::Enter);
    let ok = wait_for(Duration::from_secs(15), || s.all_text(None).lines().any(|l| l.trim() == "abc"));
    let screen = s.all_text(None);
    eprintln!("[{bin}] Kitty keyboard protocol enabled by the shell: {kitty}");
    s.write_str("exit\r");
    wait_for(Duration::from_secs(8), || s.is_exited());
    drop(plan);
    assert!(ok, "{bin}: keys misunderstood (kitty={kitty}); screen:\n{screen}");
    assert!(!screen.contains("[13u") && !screen.contains("[127u"), "{bin}: Kitty encoding displayed as-is:\n{screen}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn clavier_bash() {
    cas_clavier("bash");
}
#[test]
fn clavier_zsh() {
    cas_clavier("zsh");
}
#[test]
fn clavier_fish() {
    cas_clavier("fish");
}
#[test]
fn clavier_nushell() {
    cas_clavier("nu");
}
#[test]
fn clavier_elvish() {
    cas_clavier("elvish");
}
#[test]
fn clavier_xonsh() {
    cas_clavier("xonsh");
}
