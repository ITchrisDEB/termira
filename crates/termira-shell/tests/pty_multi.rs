//! Real multi-shell tests: for each shell found on PATH (bash, zsh, fish, nushell, elvish, xonsh), a real PTY (`termira_term::Session`)
//! with the injection plan: we type a `cd`, then a witness command, and check the OSC 133 mark cycle (A, C, D, A), OSC 7, and the command
//! line carried by the C mark (`cmdline_url`). A missing shell is reported as "skipped" and the test passes: the CI installs them all. Complements `pty.rs` (bash, zsh, fish with a user rc) for the other four shells.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use termira_shell::{prepare_with, Injection, ShellIntegrationConfig};
use termira_term::session::{PaneEvent, Session, SessionOptions, ThemeColors};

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

/// `A`, then `C`, then `D`, then `A`, as a subsequence.
fn has_acda(marks: &str) -> bool {
    let mut want = "ACDA".chars();
    let mut cur = want.next();
    for c in marks.chars() {
        if Some(c) == cur {
            cur = want.next();
            if cur.is_none() {
                return true;
            }
        }
    }
    false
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

struct Observed {
    marks: String,
    exits: Vec<Option<i32>>,
    cwd: Vec<String>,
    cmdlines: Vec<String>,
    screen: String,
    injection: Injection,
}

const PROBE: &str = "echo hello";

fn run_probe(shell: &Path, home: &Path, args: &[OsString], cfg: &ShellIntegrationConfig) -> Observed {
    let env = vec![(os("HOME"), home.into()), (os("XDG_CONFIG_HOME"), home.join(".config").into())];
    let plan = prepare_with(cfg, shell.as_os_str(), args, &env);
    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let ev = events.clone();
    let sink: termira_term::session::Sink = Arc::new(move |e| {
        if let PaneEvent::Cwd(p) = e {
            ev.lock().unwrap().push(p);
        }
    });
    let opts = SessionOptions {
        id: 1,
        argv: plan.argv.clone(),
        cwd: Some(home.into()),
        env: plan.env.clone(),
        cols: 100,
        rows: 30,
        cell_width: 8,
        cell_height: 16,
        scrollback: 1000,
        osc52_write: false,
        osc52_read: false,
        colors: ThemeColors::default(),
    };
    let s = Session::spawn(opts, sink).expect("spawn");
    assert!(wait_for(Duration::from_secs(30), || marks(&s).0.contains('A')), "no first prompt; screen:\n{}", s.screen_text());
    std::thread::sleep(Duration::from_millis(600));
    s.write_str("cd /usr\r");
    wait_for(Duration::from_secs(8), || events.lock().unwrap().iter().any(|c| c == "/usr"));
    s.write_str(&format!("{PROBE}\r"));
    wait_for(Duration::from_secs(20), || {
        let m = marks(&s).0;
        m.rfind('D').is_some_and(|d| m[d..].contains('A'))
    });
    std::thread::sleep(Duration::from_millis(400));
    let (m, d) = marks(&s);
    let cmdlines: Vec<String> = {
        let t = s.term();
        t.marks.iter().filter(|mk| mk.kind == b'C').filter_map(|mk| t.cmdline_at(mk.time_ms).map(str::to_string)).collect()
    };
    let screen = s.all_text(None);
    s.write_str("exit\r");
    wait_for(Duration::from_secs(8), || s.is_exited());
    let cwd = events.lock().unwrap().clone();
    let injection = plan.injection.clone();
    let dirs = plan.cleanup.clone();
    drop(plan);
    drop(s);
    for dir in dirs {
        assert!(!dir.exists(), "temporary file not cleaned up: {}", dir.display());
    }
    Observed { marks: m, exits: d, cwd, cmdlines, screen, injection }
}

fn check(name: &str, o: &Observed, expect_cmdline: bool) {
    eprintln!("[{name}] marks={} exits={:?} cwd={:?} injection={:?} cmdlines={:?}", o.marks, o.exits, o.cwd, o.injection, o.cmdlines);
    assert!(has_acda(&o.marks), "{name}: A C D A cycle missing in {:?}\n{}", o.marks, o.screen);
    assert!(o.cwd.iter().any(|c| c == "/usr"), "{name}: OSC 7 \"/usr\" expected, saw {:?}\n{}", o.cwd, o.screen);
    assert!(o.screen.contains("hello"), "{name}: the command output is missing\n{}", o.screen);
    if expect_cmdline {
        assert!(o.cmdlines.iter().any(|c| c.contains("echo hello")), "{name}: command line missing from the C mark: {:?}\n{}", o.cmdlines, o.screen);
    }
}

/// One test per shell; skipped cleanly when the program is not installed.
fn cas(bin: &str, force_marks: bool, expect_cmdline: bool) {
    let Some(path) = which(bin) else {
        eprintln!("[{bin}] skipped: shell missing");
        return;
    };
    let home = fake_home(bin);
    let cfg = ShellIntegrationConfig { force_marks, ..Default::default() };
    let o = run_probe(&path, &home, &[], &cfg);
    check(bin, &o, expect_cmdline);
    let _ = std::fs::remove_dir_all(home);
}


/// bash older than 4.4 (macOS ships /bin/bash 3.2): no `PS0`, so the C and D marks cannot be emitted (limit documented in docs/MACOS.md).
fn bash_without_ps0(path: &std::path::Path) -> bool {
    std::process::Command::new(path).args(["-c", "((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] < 404))"]).status().is_ok_and(|s| s.success())
}

#[test]
fn bash_cycle_et_ligne_de_commande() {
    if which("bash").is_some_and(|p| bash_without_ps0(&p)) {
        eprintln!("[bash] skipped: bash < 4.4 has no PS0");
        return;
    }
    cas("bash", false, true);
}

#[test]
fn zsh_cycle_et_ligne_de_commande() {
    cas("zsh", false, true);
}

#[test]
fn fish_cycle_et_ligne_de_commande() {
    cas("fish", false, true);
}

#[test]
fn nushell_cycle_et_ligne_de_commande() {
    cas("nu", false, true);
}

#[test]
fn elvish_cycle_et_ligne_de_commande() {
    cas("elvish", false, true);
}

#[test]
fn xonsh_cycle_et_ligne_de_commande() {
    cas("xonsh", false, true);
}
