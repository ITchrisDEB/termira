//! Ctrl+arrow in real programs: the keys are encoded by `termira_term::input` (according to the modes the program enabled) and sent to a
//! real PTY; the shell's line editor (bash/readline, zsh/zle, fish) and vim must move by word. A missing program is "skipped".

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


fn mods_touche(s: &Session, n: termira_term::input::Named, m: u8) {
    use termira_term::input::{encode_key, Key, Mods};
    let mode = *s.term().mode();
    let b = encode_key(&Key::Named(n), Mods(m), mode).expect("encoded");
    eprintln!("sent {:?}", String::from_utf8_lossy(&b));
    s.write(&b);
    std::thread::sleep(Duration::from_millis(80));
}

/// bash older than 4.4 (macOS ships /bin/bash 3.2): no `PS0`, so the C and D marks cannot be emitted (limit documented in docs/MACOS.md).
fn bash_without_ps0(path: &std::path::Path) -> bool {
    std::process::Command::new(path).args(["-c", "((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] < 404))"]).status().is_ok_and(|s| s.success())
}

fn cas_shell(bin: &str, extra_rc: Option<(&str, &str)>) {
    use termira_term::input::{Mods, Named};
    let Some(path) = which(bin) else {
        eprintln!("[{bin}] skipped: shell missing");
        return;
    };
    let home = fake_home(&format!("ca-{bin}"));
    if let Some((f, c)) = extra_rc {
        std::fs::write(home.join(f), c).unwrap();
    }
    let env = vec![(os("HOME"), home.clone().into()), (os("XDG_CONFIG_HOME"), home.join(".config").into())];
    let plan = prepare_with(&ShellIntegrationConfig::default(), path.as_os_str(), &[], &env);
    let sink: termira_term::session::Sink = Arc::new(|_| {});
    let opts = SessionOptions { id: 1, argv: plan.argv.clone(), cwd: Some(home.clone()), env: plan.env.clone(), cols: 100, rows: 30, cell_width: 8, cell_height: 16, scrollback: 1000, osc52_write: false, osc52_read: false, colors: ThemeColors::default() };
    let s = Session::spawn(opts, sink).expect("spawn");
    assert!(wait_for(Duration::from_secs(30), || marks(&s).0.contains('A')), "no first prompt");
    std::thread::sleep(Duration::from_millis(800));
    // Ctrl+Left once: before "two"; twice: before "one"; Ctrl+Right then moves forward by a word.
    tape(&s, "echo one two");
    mods_touche(&s, Named::Left, Mods::CTRL);
    tape(&s, "X");
    touche(&s, Named::Enter);
    let ok1 = wait_for(Duration::from_secs(15), || s.all_text(None).lines().any(|l| l.trim() == "one Xtwo"));
    tape(&s, "echo one two");
    mods_touche(&s, Named::Left, Mods::CTRL);
    mods_touche(&s, Named::Left, Mods::CTRL);
    tape(&s, "Y");
    touche(&s, Named::Enter);
    let ok2 = wait_for(Duration::from_secs(15), || s.all_text(None).lines().any(|l| l.trim() == "Yone two"));
    let screen = s.all_text(None);
    s.write_str("exit\r");
    wait_for(Duration::from_secs(8), || s.is_exited());
    drop(plan);
    assert!(ok1 && ok2, "{bin}: Ctrl+Left did not move by word (ok1={ok1}, ok2={ok2}); screen:\n{screen}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn ctrl_fleches_bash() {
    // readline 5.2 (bash 3.2, macOS) binds nothing on `ESC [ 1 ; 5 D`, as zsh: the user's rc binds it there.
    let old = which("bash").is_some_and(|p| bash_without_ps0(&p));
    cas_shell("bash", old.then_some((".bashrc", "PS1='bp> '\nbind '\"\\e[1;5D\": backward-word'\nbind '\"\\e[1;5C\": forward-word'\n")));
}
#[test]
fn ctrl_fleches_zsh() {
    // zsh binds nothing on `ESC [ 1 ; 5 D` by default (distribution configs, oh-my-zsh, etc. add it): the user's rc binds it here.
    cas_shell("zsh", Some((".zshrc", "PROMPT='zp> '\nbindkey '^[[1;5D' backward-word\nbindkey '^[[1;5C' forward-word\n")));
}
#[test]
fn ctrl_fleches_fish() {
    cas_shell("fish", None);
}

/// vim in insert mode: Ctrl+Left moves back by a word; the result is read from the saved file.
#[test]
fn ctrl_fleches_vim() {
    use termira_term::input::{Mods, Named};
    let Some(vim) = which("vim") else {
        eprintln!("[vim] skipped: vim missing");
        return;
    };
    let dir = std::env::temp_dir().join(format!("termira-ca-vim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.txt");
    let env = vec![(os("TERM"), os("xterm-256color")), (os("HOME"), dir.clone().into()), (os("COLORTERM"), os("truecolor"))];
    let argv = vec![vim.into_os_string(), os("-u"), os("NONE"), os("-N"), os("-n"), file.clone().into_os_string()];
    let sink: termira_term::session::Sink = Arc::new(|_| {});
    let opts = SessionOptions { id: 1, argv, cwd: Some(dir.clone()), env, cols: 100, rows: 30, cell_width: 8, cell_height: 16, scrollback: 100, osc52_write: false, osc52_read: false, colors: ThemeColors::default() };
    let s = Session::spawn(opts, sink).expect("spawn");
    std::thread::sleep(Duration::from_millis(1500));
    tape(&s, "ione two three");
    mods_touche(&s, Named::Left, Mods::CTRL);
    mods_touche(&s, Named::Left, Mods::CTRL);
    tape(&s, "X");
    mods_touche(&s, Named::Right, Mods::CTRL);
    tape(&s, "Y");
    s.write(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    tape(&s, ":wq\r");
    assert!(wait_for(Duration::from_secs(10), || s.is_exited()), "vim did not exit");
    let got = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    // Insertion at "Xtwo" (after two Ctrl+Left), then Ctrl+Right moves to the next word start.
    assert_eq!(got.trim_end(), "one Xtwo Ythree", "vim: unexpected content");
}
