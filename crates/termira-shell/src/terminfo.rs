//! `termira` terminfo file: `.ti` source, detection, and local installation (`tic -x`).

use crate::scripts::TERMINFO_SOURCE;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Name of the terminfo description.
pub const TERM_NAME: &str = "termira";

/// Embedded `.ti` source.
pub fn source() -> &'static str {
    TERMINFO_SOURCE
}

/// Directories where ncurses looks up descriptions (environment variables first, then the usual locations).
fn search_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(t) = std::env::var_os("TERMINFO") {
        v.push(PathBuf::from(t));
    }
    if let Some(h) = std::env::var_os("HOME") {
        v.push(Path::new(&h).join(".terminfo"));
    }
    if let Some(d) = std::env::var_os("TERMINFO_DIRS") {
        v.extend(std::env::split_paths(&d).filter(|p| !p.as_os_str().is_empty()));
    }
    for d in ["/etc/terminfo", "/lib/terminfo", "/usr/share/terminfo", "/usr/lib/terminfo", "/usr/local/share/terminfo"] {
        v.push(d.into());
    }
    v
}

/// True if the description `name` is installed (`x/name` layout, or the hexadecimal `78/name` layout).
pub fn is_installed(name: &str) -> bool {
    let Some(first) = name.chars().next() else { return false };
    search_dirs().iter().any(|d| d.join(first.to_string()).join(name).is_file() || d.join(format!("{:x}", first as u32)).join(name).is_file())
}

/// Result of [`install_local`].
#[derive(Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Installed in this directory.
    Installed(PathBuf),
    AlreadyInstalled,
}

/// Compiles and installs the description into `~/.terminfo` with `tic -x`. `NotFound` error if `tic` is missing.
pub fn install_local() -> io::Result<InstallOutcome> {
    if is_installed(TERM_NAME) {
        return Ok(InstallOutcome::AlreadyInstalled);
    }
    let home = std::env::var_os("HOME").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    install_into(&Path::new(&home).join(".terminfo"))
}

/// Installs into a given directory (also used by the tests).
pub fn install_into(dir: &Path) -> io::Result<InstallOutcome> {
    std::fs::create_dir_all(dir)?;
    let mut child = Command::new("tic")
        .arg("-x")
        .arg("-o")
        .arg(dir)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| if e.kind() == io::ErrorKind::NotFound { io::Error::new(io::ErrorKind::NotFound, "`tic` not found (ncurses package): terminfo not installed, TERM=xterm-256color will be used") } else { e })?;
    {
        use std::io::Write;
        child.stdin.take().expect("stdin requested").write_all(TERMINFO_SOURCE.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if out.status.success() {
        Ok(InstallOutcome::Installed(dir.to_owned()))
    } else {
        Err(io::Error::other(format!("tic failed ({}): {}", out.status, String::from_utf8_lossy(&out.stderr).trim())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_declare_le_nom() {
        assert!(source().lines().any(|l| l.starts_with("termira|")));
    }

    #[test]
    fn source_declare_smulx_setulc_sync() {
        for cap in ["Smulx=\\E[4:%p1%dm", "Setulc=\\E[58:2::", "Sync=\\E[?2026%?%p1%{1}%=%th%el%;"] {
            assert!(source().contains(cap), "missing {cap}");
        }
    }

    #[test]
    fn extensions_lisibles_par_infocmp() {
        if Command::new("tic").arg("-V").output().is_err() || Command::new("infocmp").arg("-V").output().is_err() {
            eprintln!("not tested: tic/infocmp missing");
            return;
        }
        let dir = std::env::temp_dir().join(format!("termira-ti-x-{}", std::process::id()));
        install_into(&dir).unwrap();
        let out = Command::new("infocmp").arg("-x").arg("-A").arg(&dir).arg(TERM_NAME).output().unwrap();
        let txt = String::from_utf8_lossy(&out.stdout);
        let _ = std::fs::remove_dir_all(&dir);
        for cap in ["Smulx=", "Setulc=", "Sync=", "Tc", "RGB"] {
            assert!(txt.contains(cap), "{cap} missing from: {txt}");
        }
    }

    #[test]
    fn installation_dans_un_dossier_temporaire() {
        if Command::new("tic").arg("-V").output().is_err() {
            eprintln!("not tested: tic is missing");
            return;
        }
        let dir = std::env::temp_dir().join(format!("termira-ti-{}", std::process::id()));
        assert_eq!(install_into(&dir).unwrap(), InstallOutcome::Installed(dir.clone()));
        assert!(dir.join("t/termira").is_file() || dir.join("74/termira").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
