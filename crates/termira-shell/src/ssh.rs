//! Optional remote SSH bootstrap, with no shell script at all: the remote machine runs our own
//! binary (`termira terminfo install`, written in Rust) to install the terminfo description.

/// Command to pass to `ssh -t <host>` to install the remote terminfo (requires `termira` on the host).
pub fn terminfo_install_command() -> &'static str {
    "termira terminfo install"
}

/// Remote command that installs terminfo, then attaches to (or creates) the persistent session `name`.
pub fn persistent_session_command(name: &str) -> String {
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect();
    format!("{} >/dev/null 2>&1; termira keeper attach --create {safe}", terminfo_install_command())
}

/// Remote command that installs terminfo **without** `termira` on the host: the `.ti` source is embedded in a here-document between
/// single quotes (nothing is interpreted) and compiled by `tic -x` into `~/.terminfo`. A single string, to pass to `ssh -t <host>`
/// (the terminal stays a TTY). Writes only in the host's home directory; offer it with a clear confirmation.
pub fn terminfo_via_tic_command() -> String {
    terminfo_via_tic_then("")
}

/// Like [`terminfo_via_tic_command`], followed by `after` (a shell command, run whether or not `tic` exists or succeeds: the user must
/// still get their shell). The here-document is closed before `after`, which is on its own line.
pub fn terminfo_via_tic_then(after: &str) -> String {
    let src = crate::scripts::TERMINFO_SOURCE;
    let nl = if src.ends_with('\n') { "" } else { "\n" };
    // `tic` missing on the host (minimal image without ncurses-bin / ncurses): explicit message, nothing written, the login goes on
    // with `TERM=xterm-256color`. `after` runs in every case, on its own line (after the here-document).
    format!(
        "if command -v tic >/dev/null 2>&1; then tic -x -o \"$HOME/.terminfo\" - <<'TERMIRA_TI_EOF'\n{src}{nl}TERMIRA_TI_EOF\nelse echo 'termira: tic is missing on this host (package ncurses-bin or ncurses): terminfo not installed, TERM stays xterm-256color' >&2; fi\n{after}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commande_de_session() {
        let c = persistent_session_command("ssh-web 1; rm -rf /");
        assert!(c.ends_with("keeper attach --create ssh-web1rm-rf"), "{c}");
        assert!(c.starts_with("termira terminfo install"));
    }

    #[test]
    fn la_commande_tic_installe_vraiment_le_terminfo() {
        // Run locally with a disposable HOME: the same script that ssh sends.
        if std::process::Command::new("tic").arg("-V").output().is_err() {
            eprintln!("[tic] skipped: tic is missing");
            return;
        }
        let home = std::env::temp_dir().join(format!("termira-tic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(terminfo_via_tic_command()).env("HOME", &home).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let found = std::fs::read_dir(home.join(".terminfo")).unwrap().flatten().any(|d| d.path().join("termira").exists());
        assert!(found, "termira entry missing from ~/.terminfo");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn la_suite_apres_le_document_ici_reste_du_shell_valide() {
        if std::process::Command::new("tic").arg("-V").output().is_err() {
            return;
        }
        let home = std::env::temp_dir().join(format!("termira-tic2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(terminfo_via_tic_then("echo done")).env("HOME", &home).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "done");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn sans_tic_sur_l_hote_message_clair_et_la_suite_s_execute() {
        // PATH without `tic`: only the shell builtins (`command -v`, `echo`) are available.
        let home = std::env::temp_dir().join(format!("termira-notic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let out = std::process::Command::new("/bin/sh").arg("-c").arg(terminfo_via_tic_then("echo done")).env("HOME", &home).env("PATH", home.join("vide")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "done");
        assert!(String::from_utf8_lossy(&out.stderr).contains("tic is missing"));
        assert!(!home.join(".terminfo").exists(), "nothing must be written without tic");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn la_commande_est_du_shell_posix_valide() {
        // `sh -n` parses without running: guards the quoting of the here-document in every shell used as /bin/sh.
        for sh in ["sh", "bash", "dash", "zsh", "ksh"] {
            let Ok(mut c) = std::process::Command::new(sh).arg("-n").stdin(std::process::Stdio::piped()).spawn() else { continue };
            use std::io::Write;
            c.stdin.take().unwrap().write_all(terminfo_via_tic_then("exec \"${SHELL:-sh}\" -l").as_bytes()).unwrap();
            assert!(c.wait().unwrap().success(), "{sh} -n failed");
        }
    }
}
