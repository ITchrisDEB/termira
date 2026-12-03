//! Daemon locations (socket, token, state) and authentication-token handling.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Directories of one daemon instance.
#[derive(Debug, Clone)]
pub struct Paths {
    /// Holds `mux.sock` and `token` (mode 0700).
    pub runtime: PathBuf,
    /// Holds `layout.json` and pane snapshots (mode 0700).
    pub state: PathBuf,
}

impl Paths {
    /// Default locations for the current user.
    pub fn default_for_user() -> Paths {
        // `TERMIRA_MUX_DIR`: explicit base directory (tests, multiple instances); otherwise the XDG locations.
        if let Some(d) = std::env::var_os("TERMIRA_MUX_DIR").filter(|d| !d.is_empty()) {
            return Paths::in_dir(Path::new(&d));
        }
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let runtime = match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(d) => Path::new(&d).join("termira").join("mux"),
            None => std::env::temp_dir().join(format!("termira-{uid}")).join("mux"),
        };
        let state = match (std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME")) {
            (Some(d), _) => Path::new(&d).join("termira").join("mux"),
            (None, Some(h)) => Path::new(&h).join(".local/state/termira/mux"),
            _ => runtime.join("state"),
        };
        Paths { runtime, state }
    }

    /// Explicit locations (tests, multiple instances).
    pub fn in_dir(base: &Path) -> Paths {
        Paths { runtime: base.join("run"), state: base.join("state") }
    }

    pub fn socket(&self) -> PathBuf {
        self.runtime.join("mux.sock")
    }
    pub fn token_file(&self) -> PathBuf {
        self.runtime.join("token")
    }
    pub fn layout_file(&self) -> PathBuf {
        self.state.join("layout.json")
    }
    pub fn pane_file(&self, id: u64) -> PathBuf {
        self.state.join(format!("pane-{id}.snap"))
    }
}

/// Creates `dir` with mode 0700 and rejects a directory accessible to others.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let md = fs::metadata(dir)?;
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    if std::os::unix::fs::MetadataExt::uid(&md) != uid {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the daemon directory belongs to another user"));
    }
    Ok(())
}

/// Random 256-bit token (hexadecimal) drawn from /dev/urandom.
pub fn generate_token() -> io::Result<String> {
    let mut b = [0u8; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Writes the token with mode 0600 (replaces the previous one).
pub fn write_token(paths: &Paths, token: &str) -> io::Result<()> {
    let tmp = paths.runtime.join("token.tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    f.write_all(token.as_bytes())?;
    drop(f);
    fs::rename(tmp, paths.token_file())
}

pub fn read_token(paths: &Paths) -> io::Result<String> {
    Ok(fs::read_to_string(paths.token_file())?.trim().to_string())
}

/// Constant-time comparison (length included as far as possible).
pub fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jeton() {
        let t = generate_token().unwrap();
        assert_eq!(t.len(), 64);
        assert!(token_eq(&t, &t.clone()));
        assert!(!token_eq(&t, "x"));
        assert!(!token_eq("", &t));
    }
}
