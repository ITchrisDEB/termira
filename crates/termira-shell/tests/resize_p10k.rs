//! Fast successive resizes with real zsh + the user's powerlevel10k: only one prompt must remain.
//! Skipped when zsh or ~/.p10k.zsh is missing.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use termira_shell::{prepare, Injection};
use termira_term::session::{Session, SessionOptions, Sink, ThemeColors};

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
}

fn run(delay_ms: u64, widths: &[u16]) -> Option<String> {
    let zsh = which("zsh")?;
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if !home.join(".p10k.zsh").is_file() {
        return None;
    }
    let env = vec![("HOME".into(), home.clone().into()), ("TERM".into(), "xterm-256color".into())];
    let plan = prepare(zsh.as_os_str(), &[], &env);
    assert_eq!(plan.injection, Injection::Active);
    let sink: Sink = Arc::new(|_| {});
    let mut e = plan.env.clone();
    e.push(("TERM".into(), "xterm-256color".into()));
    e.push(("HOME".into(), home.clone().into()));
    let s = Session::spawn(
        SessionOptions {
            id: 1,
            argv: plan.argv.clone(),
            cwd: Some(std::env::current_dir().unwrap()),
            env: e,
            cols: 120,
            rows: 12,
            cell_width: 8,
            cell_height: 16,
            scrollback: 1000,
            osc52_write: false,
            osc52_read: false,
            colors: ThemeColors::default(),
        },
        sink,
    )
    .ok()?;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(6) && !s.screen_text().contains('❯') && s.term().marks.iter().filter(|m| m.kind == b'B').count() == 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(800));
    s.write_str("echo one; echo two; ls /\r");
    std::thread::sleep(Duration::from_millis(1500));
    for _ in 0..3 {
        for (i, &w) in widths.iter().enumerate() {
            s.resize(w, [12u16, 9, 14, 7][i % 4], 8, 16);
            std::thread::sleep(Duration::from_millis(delay_ms));
        }
    }
    s.resize(120, 12, 8, 16);
    std::thread::sleep(Duration::from_millis(1500));
    Some(s.all_text(None))
}

fn count_prompts(txt: &str) -> usize {
    txt.lines().filter(|l| l.contains(" system") || l.contains("stem") || l.contains("19:")).count()
}

#[test]
fn redimensionnements_rapides_zsh_p10k() {
    let w = [110u16, 80, 60, 45, 70, 100, 120, 50, 90, 40, 120, 130, 125, 118, 90];
    for delay in [0u64, 5, 40] {
        let Some(txt) = run(delay, &w) else {
            eprintln!("not tested: zsh or ~/.p10k.zsh missing");
            return;
        };
        eprintln!("--- delay {delay} ms ---\n{txt}");
        assert!(count_prompts(&txt) <= 1, "copies after resizes delay={delay}:\n{txt}");
        assert_output_kept(&txt, delay);
    }
}

/// The command and its output must survive the resizes (only the prompt may be redrawn).
fn assert_output_kept(txt: &str, delay: u64) {
    let lines: Vec<&str> = txt.lines().map(str::trim).collect();
    assert!(lines.iter().any(|l| l.contains("echo one; echo two")), "the command line was lost (delay={delay}):\n{txt}");
    assert!(lines.contains(&"one") && lines.contains(&"two"), "the command output was lost (delay={delay}):\n{txt}");
}

/// Maximise and restore, several times in a row (what a double click on the title bar does).
#[test]
fn maximiser_restaurer_garde_la_sortie() {
    let w = [213u16, 96, 213, 96, 213, 96];
    for delay in [0u64, 30, 200] {
        let Some(txt) = run(delay, &w) else {
            eprintln!("not tested: zsh or ~/.p10k.zsh missing");
            return;
        };
        assert!(count_prompts(&txt) <= 1, "copies after maximise/restore delay={delay}:\n{txt}");
        assert_output_kept(&txt, delay);
    }
}
