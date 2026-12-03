//! terminfo installation on a remote host over `ssh`, with the script the launcher actually sends. Test **ignored by default**: it requires an
//! SSH server reachable without a password. `TERMIRA_SSH_HOST=user@host cargo test -p termira-shell --test ssh_reel -- --ignored --nocapture`
//! (the CI does not run it).

use std::process::Command;

#[test]
#[ignore = "requires an SSH server: set TERMIRA_SSH_HOST"]
fn installe_le_terminfo_sur_l_hote_distant() {
    let Some(host) = std::env::var_os("TERMIRA_SSH_HOST") else {
        eprintln!("[ssh] skipped: TERMIRA_SSH_HOST is not set");
        return;
    };
    let script = termira_shell::ssh::terminfo_via_tic_then("ls \"$HOME\"/.terminfo/*/termira");
    let out = Command::new("ssh")
        .args(["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null"])
        .arg(&host)
        .arg(format!("rm -rf \"$HOME/.terminfo\"; {script}"))
        .output()
        .expect("ssh");
    let (o, e) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "ssh failed: {e}");
    assert!(o.contains("termira"), "terminfo entry missing: {o} / {e}");
}

/// Host **without `tic`** (e.g. a minimal image): explicit message on stderr, nothing written under `~/.terminfo`, the continuation
/// (the login shell) still runs. `TERMIRA_SSH_NOTIC_HOST=user@host cargo test -p termira-shell --test ssh_reel -- --ignored`
#[test]
#[ignore = "requires an SSH server without tic: set TERMIRA_SSH_NOTIC_HOST"]
fn hote_sans_tic_message_explicite_et_shell_continue() {
    let Some(host) = std::env::var_os("TERMIRA_SSH_NOTIC_HOST") else {
        eprintln!("[ssh] skipped: TERMIRA_SSH_NOTIC_HOST is not set");
        return;
    };
    let script = termira_shell::ssh::terminfo_via_tic_then("echo SHELL_CONTINUES; ls -d \"$HOME\"/.terminfo 2>&1 || echo NO_TERMINFO_DIR");
    let out = Command::new("ssh")
        .args(["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null"])
        .arg(&host)
        .arg(format!("rm -rf \"$HOME/.terminfo\"; {script}"))
        .output()
        .expect("ssh");
    let (o, e) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "ssh failed: {e}");
    assert!(e.contains("tic is missing"), "explicit message missing: {e}");
    assert!(o.contains("SHELL_CONTINUES") && o.contains("NO_TERMINFO_DIR"), "{o} / {e}");
}
