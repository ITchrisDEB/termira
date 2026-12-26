//! Generate the documentation and install, without a Makefile.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The binary `cargo build --release` just made: in `CARGO_TARGET_DIR` when it is set, else in `target/`.
fn release_bin(root: &Path) -> PathBuf {
    let dir = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).map_or_else(|| root.join("target"), |d| if d.is_absolute() { d } else { root.join(d) });
    dir.join("release").join("termira")
}

fn build(root: &Path) -> bool {
    Command::new("cargo")
        .args(["build", "--release", "-p", "termira"])
        .current_dir(root)
        .status()
        .is_ok_and(|s| s.success())
}

fn run_to_file(bin: &Path, args: &[&str], out: &Path) -> bool {
    match Command::new(bin).args(args).output() {
        Ok(o) if o.status.success() => std::fs::write(out, o.stdout).is_ok(),
        _ => false,
    }
}

pub fn regenerate_docs(root: &Path) -> ExitCode {
    if !build(root) {
        return ExitCode::FAILURE;
    }
    let bin = release_bin(root);
    let ok = Command::new(&bin).args(["man", "--dir"]).arg(root.join("man")).status().is_ok_and(|s| s.success())
        && [("bash", "bash"), ("zsh", "zsh"), ("fish", "fish"), ("elvish", "elv")].iter().all(|(sh, ext)| run_to_file(&bin, &["completions", sh], &root.join(format!("completions/termira.{ext}"))));
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::copy(from, to).map(|_| ())
}

pub fn install(root: &Path, prefix: &str) -> ExitCode {
    if !build(root) {
        return ExitCode::FAILURE;
    }
    let p = Path::new(prefix);
    let mut jobs: Vec<(PathBuf, PathBuf)> = vec![
        (release_bin(root), p.join("bin/termira")),
        (root.join("completions/termira.bash"), p.join("share/bash-completion/completions/termira")),
        (root.join("completions/termira.zsh"), p.join("share/zsh/site-functions/_termira")),
        (root.join("completions/termira.fish"), p.join("share/fish/vendor_completions.d/termira.fish")),
        (root.join("data/termira.desktop"), p.join("share/applications/termira.desktop")),
    ];
    // Application icon (taken from the logo): vector and PNG, in the hicolor theme.
    jobs.push((root.join("data/icons/termira.svg"), p.join("share/icons/hicolor/scalable/apps/termira.svg")));
    for n in [16, 22, 24, 32, 48, 64, 128, 256, 512] {
        jobs.push((root.join(format!("data/icons/termira-{n}.png")), p.join(format!("share/icons/hicolor/{n}x{n}/apps/termira.png"))));
    }
    if let Ok(rd) = std::fs::read_dir(root.join("man")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let section = if name.ends_with(".5") { "man5" } else { "man1" };
            jobs.push((e.path(), p.join("share/man").join(section).join(&name)));
        }
    }
    for (from, to) in jobs {
        if let Err(e) = copy(&from, &to) {
            eprintln!("{} -> {} : {e}", from.display(), to.display());
            return ExitCode::FAILURE;
        }
    }
    println!("installed in {prefix}");
    ExitCode::SUCCESS
}
