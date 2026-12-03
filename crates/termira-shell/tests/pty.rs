//! Real tests: each installed shell is launched in a real PTY (termira-term) with the injection plan, receives
//! a command, and we check the order of OSC 133 marks, the exit code, OSC 7, and loading of
//! the user's rc. Missing shells are reported as "not tested: shell missing".

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use termira_shell::{prepare, prepare_with, Injection, ShellIntegrationConfig};
use termira_term::session::{PaneEvent, Session, SessionOptions, ThemeColors};

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
}

fn os(s: &str) -> OsString {
    s.into()
}

/// Fake HOME with rc files that prove they were loaded (TERMIRA_RC_LOADED) and set a simple prompt.
fn fake_home(tag: &str, extra_rc: &str) -> PathBuf {
    // Unique number: two tests in the same process that use the same tag must not delete each other's directory.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let h = std::env::temp_dir().join(format!("termira-test-home-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&h);
    std::fs::create_dir_all(h.join(".config/fish")).unwrap();
    let w = |p: &str, c: &str| std::fs::write(h.join(p), c).unwrap();
    w(".bashrc", &format!("export TERMIRA_RC_LOADED=bashrc\nPS1='bp> '\n{extra_rc}\n"));
    w(".zshrc", &format!("export TERMIRA_RC_LOADED=zshrc\nPROMPT='zp> '\n{extra_rc}\n"));
    w(".config/fish/config.fish", &format!("set -gx TERMIRA_RC_LOADED fishrc\nfunction fish_prompt; echo -n 'fp> '; end\n{extra_rc}\n"));
    h
}

struct Run {
    marks: String,
    exit_of_d: Vec<Option<i32>>,
    cwd: Vec<String>,
    screen: String,
    injection: Injection,
    /// Command lines joined to the C marks (`133;C;cmdline_url=…`), in order.
    cmdlines: Vec<String>,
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

/// Launches `shell` in `home`, runs `cd /usr; echo RC=$TERMIRA_RC_LOADED; false`, and returns what was observed.
fn run_shell(shell: &Path, home: &Path, args: &[OsString]) -> Run {
    run_shell_env(shell, home, args, &[])
}

fn run_shell_env(shell: &Path, home: &Path, args: &[OsString], extra: &[(OsString, OsString)]) -> Run {
    run_shell_cfg(shell, home, args, extra, &ShellIntegrationConfig::default())
}

fn run_shell_cfg(shell: &Path, home: &Path, args: &[OsString], extra: &[(OsString, OsString)], cfg: &ShellIntegrationConfig) -> Run {
    let mut env = vec![(os("HOME"), home.into()), (os("XDG_CONFIG_HOME"), home.join(".config").into())];
    env.extend(extra.iter().cloned());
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
    // First prompt: at least one A mark (then B for shells that emit it).
    assert!(wait_for(Duration::from_secs(15), || marks(&s).0.contains('A')), "no first prompt; screen: {}", s.screen_text());
    std::thread::sleep(Duration::from_millis(500));
    s.write_str("cd /usr; echo RC=$TERMIRA_RC_LOADED; false\r");
    // Done = a D followed by a new A.
    wait_for(Duration::from_secs(15), || {
        let m = marks(&s).0;
        m.rfind('D').is_some_and(|d| m[d..].contains('A'))
    });
    std::thread::sleep(Duration::from_millis(300));
    let (m, d) = marks(&s);
    let screen = s.all_text(None);
    let cmdlines: Vec<String> = {
        let t = s.term();
        t.marks.iter().filter(|m| m.kind == b'C').filter_map(|m| t.cmdline_at(m.time_ms).map(str::to_string)).collect()
    };
    s.write_str("exit\r");
    wait_for(Duration::from_secs(5), || s.is_exited());
    let cwd = events.lock().unwrap().clone();
    let injection = plan.injection.clone();
    drop(s);
    let dirs: Vec<PathBuf> = plan.cleanup.clone();
    drop(plan);
    for d in dirs {
        assert!(!d.exists(), "temporary file not cleaned up: {}", d.display());
    }
    Run { marks: m, exit_of_d: d, cwd, screen, injection, cmdlines }
}

/// `A .. C .. D .. A` as a subsequence of `marks`.
fn has_cycle(marks: &str) -> bool {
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

fn check(name: &str, r: &Run, rc: &str, expect_b: bool) {
    eprintln!("[{name}] marks={} exits={:?} cwd={:?} injection={:?}", r.marks, r.exit_of_d, r.cwd, r.injection);
    assert!(has_cycle(&r.marks), "{name}: A C D A cycle missing in {:?}\n{}", r.marks, r.screen);
    if expect_b {
        let first_a = r.marks.find('A').unwrap();
        assert!(r.marks[first_a..].starts_with("AB"), "{name}: B must follow A: {}", r.marks);
        let c = r.marks.find('C').unwrap();
        assert!(r.marks[..c].ends_with('B'), "{name}: B must precede C: {}", r.marks);
    }
    assert!(r.exit_of_d.contains(&Some(1)), "{name}: exit code 1 expected, saw {:?}", r.exit_of_d);
    assert!(r.cwd.iter().any(|c| c == "/usr"), "{name}: OSC 7 /usr expected, saw {:?}", r.cwd);
    // bash, zsh, and fish send the typed command with the C mark (exact text, useful when the theme redraws the prompt).
    if matches!(name, "bash" | "bash -l" | "zsh" | "fish") {
        assert!(r.cmdlines.iter().any(|c| c.contains("echo RC=$TERMIRA_RC_LOADED")), "{name}: command line missing from the C mark: {:?}", r.cmdlines);
    }
    assert!(r.screen.contains(&format!("RC={rc}")), "{name}: the user's rc was not loaded\n{}", r.screen);
}

fn shell_test(name: &str, rc: &str, expect_b: bool, args: &[&str]) {
    let Some(path) = which(name) else {
        eprintln!("[{name}] not tested: shell missing");
        return;
    };
    let home = fake_home(name, "");
    let args: Vec<OsString> = args.iter().map(|a| os(a)).collect();
    let r = run_shell(&path, &home, &args);
    // A login shell may inherit a system integration (VTE, WezTerm) that already sets the marks: ours then steps aside.
    let label = if args.iter().any(|a| a == "-l") { format!("{name} -l") } else { name.to_string() };
    check(&label, &r, rc, expect_b);
    let _ = std::fs::remove_dir_all(home);
}


/// bash older than 4.4 (macOS ships /bin/bash 3.2): no `PS0`, so the C and D marks cannot be emitted (limit documented in docs/MACOS.md).
fn bash_without_ps0(path: &std::path::Path) -> bool {
    std::process::Command::new(path).args(["-c", "((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] < 404))"]).status().is_ok_and(|s| s.success())
}

#[test]
fn bash_reel() {
    if which("bash").is_some_and(|p| bash_without_ps0(&p)) {
        eprintln!("[bash] not tested: bash < 4.4 has no PS0");
        return;
    }
    shell_test("bash", "bashrc", true, &[]);
}

#[test]
fn bash_login_reel() {
    // Login shell: the user's profile is replayed, then the .bashrc it loads.
    let Some(path) = which("bash") else {
        eprintln!("[bash -l] not tested: shell missing");
        return;
    };
    if bash_without_ps0(&path) {
        eprintln!("[bash -l] not tested: bash < 4.4 has no PS0");
        return;
    }
    let home = fake_home("bashl", "");
    std::fs::write(home.join(".bash_profile"), "[ -r ~/.bashrc ] && . ~/.bashrc\n").unwrap();
    // /etc/profile.d/wezterm.sh (if present) already sets marks without C in bash: we neutralize it here;
    // the "system integration already active" case is covered by zsh_login_reel.
    let r = run_shell_env(&path, &home, &[os("-l")], &[(os("WEZTERM_SHELL_SKIP_ALL"), os("1"))]);
    check("bash -l", &r, "bashrc", true);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn bash_prompt_command_termine_par_point_virgule() {
    // `PROMPT_COMMAND="history -a; "` (common, inherited or set in .bashrc): once wrapped by the integration
    // it used to give `history -a; ;` and a syntax error on every prompt, with no marks.
    let Some(path) = which("bash") else {
        eprintln!("[bash PROMPT_COMMAND] not tested: shell missing");
        return;
    };
    if bash_without_ps0(&path) {
        eprintln!("[bash PROMPT_COMMAND] not tested: bash < 4.4 has no PS0");
        return;
    }
    for (rc, env) in [("PROMPT_COMMAND='history -a; '", None), ("", Some("true &")), ("", Some("history -a; "))] {
        let home = fake_home("bashpc", rc);
        let extra: Vec<(OsString, OsString)> = env.map(|v| (os("PROMPT_COMMAND"), os(v))).into_iter().collect();
        let r = run_shell_env(&path, &home, &[], &extra);
        assert!(!r.screen.contains("syntax error") && !r.screen.contains("erreur de syntaxe"), "rc={rc:?} env={env:?}: {}", r.screen);
        check("bash", &r, "bashrc", true);
        let _ = std::fs::remove_dir_all(home);
    }
}

#[test]
fn zsh_reel() {
    shell_test("zsh", "zshrc", true, &[]);
}

#[test]
fn zsh_login_reel() {
    shell_test("zsh", "zshrc", true, &["-l"]);
}

#[test]
fn zsh_zdotdir_utilisateur_respecte() {
    // The user's ZDOTDIR (set in the environment) must be chained, not lost.
    let Some(path) = which("zsh") else {
        eprintln!("[zsh ZDOTDIR] not tested: shell missing");
        return;
    };
    let home = fake_home("zshz", "");
    let zd = home.join("zd");
    std::fs::create_dir_all(&zd).unwrap();
    std::fs::write(zd.join(".zshrc"), "export TERMIRA_RC_LOADED=zdotdir\nPROMPT='zp> '\n").unwrap();
    let env = vec![(os("HOME"), home.clone().into()), (os("ZDOTDIR"), zd.into())];
    let plan = prepare(path.as_os_str(), &[], &env);
    assert_eq!(plan.injection, Injection::Active);
    let o = std::process::Command::new(&plan.argv[0])
        .args(&plan.argv[1..])
        .arg("-c")
        .arg("true")
        .output()
        .unwrap();
    assert!(o.status.success());
    let tmp = plan.env.iter().find(|(k, _)| k == "TERMIRA_ZDOTDIR_ORIG").map(|(_, v)| PathBuf::from(v)).unwrap();
    assert!(tmp.ends_with("zd"));
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn fish_reel() {
    // fish >= 4.0 emits OSC 133 itself (no B guaranteed); we add OSC 7.
    shell_test("fish", "fishrc", false, &[]);
}

#[test]
fn fish_script_porte_force() {
    // Force injection of the marks (script ported from Ghostty) even if fish already emits them: duplicates expected,
    // but the cycle must stay correct.
    let Some(path) = which("fish") else {
        eprintln!("[fish forced] not tested: shell missing");
        return;
    };
    let home = fake_home("fishf", "");
    let cfg = ShellIntegrationConfig { force_marks: true, ..Default::default() };
    let r = run_shell_cfg(&path, &home, &[], &[], &cfg);
    check("fish forced", &r, "fishrc", false);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn desactivation_ne_pose_rien() {
    let Some(path) = which("bash") else { return };
    let home = fake_home("off", "");
    let cfg = ShellIntegrationConfig { enabled: false, ..Default::default() };
    let plan = prepare_with(&cfg, path.as_os_str(), &[], &[]);
    assert_eq!(plan.injection, Injection::Disabled);
    assert!(plan.cleanup.is_empty());
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn shells_absents_declares() {
    for n in ["nu", "elvish", "xonsh"] {
        if which(n).is_none() {
            eprintln!("[{n}] not tested: shell missing");
        } else {
            // Present: the generic test validates mark order (per-shell test rc not provided).
            eprintln!("[{n}] present but without a test rc: see docs/SHELLS.md");
        }
    }
}

#[test]
fn starship_respecte_si_installe() {
    let Some(star) = which("starship") else {
        eprintln!("[starship] not tested: starship missing");
        return;
    };
    for (sh, rc) in [("bash", "bashrc"), ("zsh", "zshrc")] {
        let Some(path) = which(sh) else { continue };
        let init = format!("eval \"$({} init {sh})\"", star.display());
        let home = fake_home(&format!("star-{sh}"), &init);
        let r = run_shell(&path, &home, &[]);
        check(&format!("{sh}+starship"), &r, rc, true);
        let _ = std::fs::remove_dir_all(home);
    }
}

#[test]
fn oh_my_posh_respecte_si_installe() {
    let Some(omp) = which("oh-my-posh") else {
        eprintln!("[oh-my-posh] not tested: oh-my-posh missing");
        return;
    };
    for (sh, rc) in [("bash", "bashrc"), ("zsh", "zshrc")] {
        let Some(path) = which(sh) else { continue };
        let init = format!("eval \"$({} init {sh})\"", omp.display());
        let home = fake_home(&format!("omp-{sh}"), &init);
        let r = run_shell(&path, &home, &[]);
        check(&format!("{sh}+oh-my-posh"), &r, rc, true);
        let _ = std::fs::remove_dir_all(home);
    }
}

/// Launches zsh with `rc` as `.zshrc` and returns the session (first prompt reached) plus the cleanup guard.
fn zsh_prompt_session(rc: &str) -> Option<(Session, PathBuf, termira_shell::SpawnPlan)> {
    let path = which("zsh")?;
    let home = fake_home("zshp", "");
    std::fs::write(home.join(".zshrc"), rc).unwrap();
    let env = vec![(os("HOME"), home.clone().into()), (os("XDG_CONFIG_HOME"), home.join(".config").into())];
    let plan = prepare_with(&ShellIntegrationConfig::default(), path.as_os_str(), &[], &env);
    let sink: termira_term::session::Sink = Arc::new(|_| {});
    let opts = SessionOptions {
        id: 1,
        argv: plan.argv.clone(),
        cwd: Some(home.clone()),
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
    assert!(wait_for(Duration::from_secs(15), || marks(&s).0.contains("AB")), "no first prompt; screen: {}", s.screen_text());
    std::thread::sleep(Duration::from_millis(500));
    Some((s, home, plan))
}

fn mark_rows(s: &Session) -> Vec<(char, i64)> {
    s.term().marks.iter().map(|m| (m.kind as char, m.row)).collect()
}

/// Prompt like the user's: two lines, right prompt, PROMPT_SUBST. Each prompt must give exactly `A` then `B`,
/// with `A` on the first line of the prompt and `B` on the last, and a SIGWINCH redraw must not lose them.
fn multiline_prompt_checks(rc: &str, label: &str) {
    let Some((s, home, plan)) = zsh_prompt_session(rc) else {
        eprintln!("[{label}] not tested: shell missing");
        return;
    };
    let m0 = mark_rows(&s);
    eprintln!("[{label}] after first prompt: {m0:?}");
    let kinds: String = m0.iter().map(|m| m.0).collect();
    assert!(kinds.starts_with("AB") && kinds.matches('A').count() == 1, "{label}: expected a single A then B, got {kinds}");
    let (a, b) = (m0[0].1, m0[1].1);
    assert_eq!(b - a, 1, "{label}: B must be on the second (last) prompt line, A on the first: {m0:?}");
    s.write_str("true\r");
    assert!(wait_for(Duration::from_secs(10), || marks(&s).0.matches('A').count() >= 2), "{label}: no second prompt: {:?}\n{}", mark_rows(&s), s.screen_text());
    std::thread::sleep(Duration::from_millis(300));
    let m1 = mark_rows(&s);
    eprintln!("[{label}] after a command: {m1:?}");
    let kinds: String = m1.iter().map(|m| m.0).collect();
    assert!(kinds.ends_with("ABCDAB"), "{label}: unexpected sequence {kinds}");
    {
        let t = s.term();
        let cmds: Vec<&str> = t.marks.iter().filter(|m| m.kind == b'C').filter_map(|m| t.cmdline_at(m.time_ms)).collect();
        assert!(cmds.contains(&"true"), "{label}: command line missing from the C mark: {cmds:?}");
    }
    // Resize: the shell redraws its prompt on SIGWINCH; there must still be one A and one B for the live prompt.
    let before = marks(&s).0.len();
    s.resize(60, 30, 8, 16);
    std::thread::sleep(Duration::from_millis(800));
    let m2 = mark_rows(&s);
    eprintln!("[{label}] after resize: {m2:?}\n{}", s.screen_text());
    let kinds: String = m2.iter().map(|m| m.0).collect();
    assert!(kinds.ends_with("AB"), "{label}: live prompt lost its marks after resize: {kinds} (before: {before})");
    s.write_str("exit\r");
    wait_for(Duration::from_secs(5), || s.is_exited());
    drop(s);
    drop(plan);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn zsh_prompt_multiligne_rprompt_subst() {
    multiline_prompt_checks(
        "setopt prompt_subst\nPROMPT=$'%F{blue}%~%f\\n%# '\nRPROMPT='%F{green}${PWD:t}%f'\n",
        "zsh multiline+RPROMPT",
    );
}

#[test]
fn zsh_powerlevel10k_marques() {
    let theme = "/usr/share/zsh-theme-powerlevel10k/powerlevel10k.zsh-theme";
    if !Path::new(theme).is_file() {
        eprintln!("[zsh p10k] not tested: powerlevel10k missing");
        return;
    }
    let rc = format!(
        "typeset -g POWERLEVEL9K_DISABLE_CONFIGURATION_WIZARD=true POWERLEVEL9K_INSTANT_PROMPT=off\n\
         typeset -g POWERLEVEL9K_LEFT_PROMPT_ELEMENTS=(dir newline prompt_char) POWERLEVEL9K_RIGHT_PROMPT_ELEMENTS=(time)\n\
         source {theme}\n"
    );
    multiline_prompt_checks(&rc, "zsh p10k");
}
