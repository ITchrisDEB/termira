//! Injection mechanisms, one file per shell. Each one modifies `Ctx` (arguments, environment, temporary
//! files) and returns an [`Injection`]; none of them touches the user's files.

mod bash;
mod elvish;
mod fish;
mod nushell;
mod xonsh;
mod zsh;

use crate::config::ShellIntegrationConfig;
use crate::detect::{lookup, NativeMarks, ShellInfo, ShellKind};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Result of the injection attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Injection {
    /// Scripts injected automatically.
    Active,
    /// The shell already emits the marks: nothing to inject (explanation).
    Native(String),
    /// Incomplete injection: manual action required (explanation).
    Partial(String),
    /// Disabled by the configuration.
    Disabled,
    /// Shell without integration (explicit message).
    Unsupported(String),
    /// Not injected for a reason specific to the command line (`-c`, script...).
    Skipped(String),
    /// Failed to create the files: the shell is launched as-is.
    Failed(String),
}

/// Context shared by the injectors.
pub(crate) struct Ctx<'a> {
    pub info: &'a ShellInfo,
    pub cfg: &'a ShellIntegrationConfig,
    pub native: NativeMarks,
    /// Shell arguments (excluding the program), mutable.
    pub args: Vec<OsString>,
    /// Variables set or modified by the injection.
    pub set_env: Vec<(OsString, OsString)>,
    pub base_env: &'a [(OsString, OsString)],
    pub cleanup: Vec<PathBuf>,
    tmp: Option<PathBuf>,
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

impl<'a> Ctx<'a> {
    pub fn new(info: &'a ShellInfo, cfg: &'a ShellIntegrationConfig, args: &[OsString], base_env: &'a [(OsString, OsString)]) -> Self {
        Ctx { info, cfg, native: if cfg.force_marks { NativeMarks::default() } else { info.native_marks() }, args: args.to_vec(), set_env: Vec::new(), base_env, cleanup: Vec::new(), tmp: None }
    }

    pub fn set(&mut self, k: &str, v: impl Into<OsString>) {
        let v = v.into();
        self.set_env.retain(|(ek, _)| ek != k);
        self.set_env.push((k.into(), v));
    }

    /// Current value of a variable (modifications, then the supplied `env`, then the process).
    pub fn get(&self, k: &str) -> Option<OsString> {
        match self.set_env.iter().rev().find(|(ek, _)| ek == k) {
            Some((_, v)) => Some(v.clone()),
            None => lookup(self.base_env, k),
        }
    }

    /// Private temporary directory (0700), created on demand; removed with the plan.
    pub fn tmp(&mut self) -> io::Result<PathBuf> {
        if let Some(p) = &self.tmp {
            return Ok(p.clone());
        }
        let base = self.get("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir);
        for _ in 0..100 {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
            let dir = base.join(format!("termira-shell-{}-{n}-{nanos:x}", std::process::id()));
            #[cfg(unix)]
            let made = fs::DirBuilder::new().mode(0o700).create(&dir);
            match made {
                Ok(()) => {
                    self.cleanup.push(dir.clone());
                    self.tmp = Some(dir.clone());
                    return Ok(dir);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "temporary directory not found"))
    }

    /// Writes `rel` (subdirectories created) into the temporary directory and returns its path.
    pub fn write(&mut self, rel: &str, content: &str) -> io::Result<PathBuf> {
        let path = self.tmp()?.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, content)?;
        #[cfg(unix)]
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(path)
    }

    /// `XDG_DATA_DIRS` prefixed with `dir` (the specification default if absent).
    pub fn prepend_xdg(&mut self, dir: &Path) {
        let old = self.get("XDG_DATA_DIRS").filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let mut v = OsString::from(dir);
        v.push(":");
        v.push(old);
        self.set("XDG_DATA_DIRS", v);
        self.set("TERMIRA_XDG_DIR", dir);
    }

    pub fn features(&mut self) {
        let f = self.cfg.features();
        self.set("TERMIRA_FEATURES", f);
    }

    /// True if a grouped short argument (`-ic`) contains the letter `c`, or if there is an operand (script).
    pub fn non_interactive_hint(&self, long_cmd: &[&str]) -> Option<String> {
        let mut prev = String::new();
        for a in &self.args {
            let s = a.to_string_lossy();
            let was = std::mem::replace(&mut prev, s.to_string());
            if matches!(was.as_str(), "--rcfile" | "--init-file" | "-o" | "+o" | "-O" | "+O" | "--init-command" | "-d") {
                continue; // option value
            }
            if s == "--" {
                break;
            }
            if long_cmd.contains(&&*s) || (s.starts_with('-') && !s.starts_with("--") && s.contains('c')) {
                return Some(format!("non-interactive execution ({s})"));
            }
            if !s.starts_with('-') {
                return Some(format!("operand \"{s}\": running a script"));
            }
        }
        None
    }
}

/// POSIX single quotes.
pub(crate) fn sh_quote(p: &OsStr) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
}

pub(crate) fn run(ctx: &mut Ctx) -> io::Result<Injection> {
    match ctx.info.kind {
        ShellKind::Bash => bash::inject(ctx),
        ShellKind::Zsh => zsh::inject(ctx),
        ShellKind::Fish => fish::inject(ctx),
        ShellKind::Nushell => nushell::inject(ctx),
        ShellKind::Elvish => elvish::inject(ctx),
        ShellKind::Xonsh => xonsh::inject(ctx),
        other => Ok(Injection::Unsupported(other.fallback_message().unwrap_or_default())),
    }
}
