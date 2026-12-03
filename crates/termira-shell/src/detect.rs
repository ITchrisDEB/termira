//! Shell detection: launched binary, `$SHELL`, name, version (`--version`).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Recognized shell family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellKind {
    Bash,
    Zsh,
    Fish,
    Nushell,
    Elvish,
    Xonsh,
    // Shells that are recognized but have no injection: a clean fallback with a message.
    Dash,
    Sh,
    Ksh,
    Tcsh,
    Unknown,
}

impl ShellKind {
    /// Recognizes a shell from its binary name (`-bash`, `/usr/bin/zsh`...).
    pub fn from_name(name: &str) -> ShellKind {
        let base = name.rsplit('/').next().unwrap_or(name);
        let base = base.trim_start_matches('-').to_ascii_lowercase();
        let base = base.as_str();
        match base {
            "bash" => ShellKind::Bash,
            "zsh" => ShellKind::Zsh,
            "fish" => ShellKind::Fish,
            "nu" | "nushell" => ShellKind::Nushell,
            "elvish" => ShellKind::Elvish,
            "xonsh" => ShellKind::Xonsh,
            "dash" | "ash" => ShellKind::Dash,
            "sh" => ShellKind::Sh,
            "ksh" | "ksh93" | "mksh" | "pdksh" | "oksh" => ShellKind::Ksh,
            "tcsh" | "csh" => ShellKind::Tcsh,
            _ => ShellKind::Unknown,
        }
    }

    /// Short, stable name (configuration key).
    pub fn name(self) -> &'static str {
        match self {
            ShellKind::Bash => "bash",
            ShellKind::Zsh => "zsh",
            ShellKind::Fish => "fish",
            ShellKind::Nushell => "nushell",
            ShellKind::Elvish => "elvish",
            ShellKind::Xonsh => "xonsh",
            ShellKind::Dash => "dash",
            ShellKind::Sh => "sh",
            ShellKind::Ksh => "ksh",
            ShellKind::Tcsh => "tcsh",
            ShellKind::Unknown => "inconnu",
        }
    }

    /// True for the shells (six) whose integration we know how to inject.
    pub fn is_supported(self) -> bool {
        matches!(
            self,
            ShellKind::Bash | ShellKind::Zsh | ShellKind::Fish | ShellKind::Nushell | ShellKind::Elvish | ShellKind::Xonsh
        )
    }

    /// Explicit message for shells without integration (`None` if supported).
    pub fn fallback_message(self) -> Option<String> {
        let why = match self {
            ShellKind::Dash | ShellKind::Sh => "minimal POSIX shell with no prompt hook (no PROMPT_COMMAND or precmd)",
            ShellKind::Ksh => "ksh offers no usable prompt hook without rewriting PS1 on every command",
            ShellKind::Tcsh => "tcsh/csh: no integration provided (precmd alias without a reliable exit status)",
            ShellKind::Unknown => "unrecognized shell",
            _ => return None,
        };
        Some(format!(
            "shell integration disabled for {}: {}. Features based on OSC 133/OSC 7 (prompt jump, \
             last result, current directory) are unavailable; use bash, zsh, fish, nushell, elvish, or xonsh.",
            self.name(),
            why
        ))
    }
}

/// Version number `major.minor.patch` (missing components = 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Version {
        Version { major, minor, patch }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Extracts the first `x.y[.z]` version from `--version` output.
pub fn parse_version(output: &str) -> Option<Version> {
    let bytes = output.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_digit()) {
            let rest = &output[i..];
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
            let mut it = rest[..end].trim_end_matches('.').split('.').map(|p| p.parse::<u32>().ok());
            if let (Some(Some(major)), Some(Some(minor))) = (it.next(), it.next()) {
                let patch = it.next().flatten().unwrap_or(0);
                return Some(Version { major, minor, patch });
            }
            i += end.max(1);
        } else {
            i += 1;
        }
    }
    None
}

/// What is known about a shell before launching it.
#[derive(Debug, Clone)]
pub struct ShellInfo {
    pub kind: ShellKind,
    /// Program as requested (possibly without a path).
    pub program: PathBuf,
    pub version: Option<Version>,
}

/// Marks the shell emits on its own (nothing to inject again).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NativeMarks {
    pub osc133: bool,
    pub osc7: bool,
}

impl ShellInfo {
    /// Native marks by version: fish >= 4.0 (basic OSC 133), nushell >= 0.96 (OSC 133 and OSC 7).
    pub fn native_marks(&self) -> NativeMarks {
        let Some(v) = self.version else { return NativeMarks::default() };
        match self.kind {
            ShellKind::Fish if v >= Version::new(4, 0, 0) => NativeMarks { osc133: true, osc7: false },
            ShellKind::Nushell if v >= Version::new(0, 96, 0) => NativeMarks { osc133: true, osc7: true },
            _ => NativeMarks::default(),
        }
    }
}

/// Detects the shell. Empty `program`: use `$SHELL` (from `env`, then the process environment),
/// then `/bin/sh`. The version is queried from the binary (`--version`, 2 s maximum).
pub fn detect(program: &OsStr, env: &[(OsString, OsString)]) -> ShellInfo {
    let program: PathBuf = if program.is_empty() {
        lookup(env, "SHELL").filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback_shell()))
    } else {
        PathBuf::from(program)
    };
    let kind = ShellKind::from_name(&program.to_string_lossy());
    let version = if kind.is_supported() { query_version(&program) } else { None };
    ShellInfo { kind, program, version }
}

/// Shell used when `$SHELL` is not set: `/bin/sh`.
pub fn fallback_shell() -> OsString {
    OsString::from("/bin/sh")
}

/// Runs `<shell> --version` with a 2 s timeout.
pub fn query_version(program: &Path) -> Option<Version> {
    let program = program.to_owned();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let out = Command::new(&program).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output();
        let _ = tx.send(out.ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()));
    });
    rx.recv_timeout(Duration::from_secs(2)).ok().flatten().and_then(|s| parse_version(&s))
}

/// Value of a variable: the supplied `env` list first, then the current process.
pub fn lookup(env: &[(OsString, OsString)], key: &str) -> Option<OsString> {
    env.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.clone()).or_else(|| std::env::var_os(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms() {
        assert_eq!(ShellKind::from_name("/usr/bin/zsh"), ShellKind::Zsh);
        assert_eq!(ShellKind::from_name("-bash"), ShellKind::Bash);
        assert_eq!(ShellKind::from_name("nu"), ShellKind::Nushell);
        assert_eq!(ShellKind::from_name("dash"), ShellKind::Dash);
        assert_eq!(ShellKind::from_name("zorglub"), ShellKind::Unknown);
        assert!(ShellKind::Dash.fallback_message().unwrap().contains("dash"));
        assert!(ShellKind::Fish.fallback_message().is_none());
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("GNU bash, version 5.3.20(1)-release (x86_64)"), Some(Version::new(5, 3, 20)));
        assert_eq!(parse_version("fish, version 4.9.3"), Some(Version::new(4, 9, 3)));
        assert_eq!(parse_version("zsh 5.9 (x86_64-pc-linux-gnu)"), Some(Version::new(5, 9, 0)));
        assert_eq!(parse_version("0.99.1"), Some(Version::new(0, 99, 1)));
        assert_eq!(parse_version("xonsh/0.18.4"), Some(Version::new(0, 18, 4)));
        assert_eq!(parse_version("nothing"), None);
    }

    #[test]
    fn marques_natives() {
        let mk = |kind, v| ShellInfo { kind, program: "x".into(), version: Some(v) };
        assert!(mk(ShellKind::Fish, Version::new(4, 1, 0)).native_marks().osc133);
        assert!(!mk(ShellKind::Fish, Version::new(3, 7, 1)).native_marks().osc133);
        assert!(mk(ShellKind::Nushell, Version::new(0, 99, 0)).native_marks().osc7);
        assert!(!mk(ShellKind::Nushell, Version::new(0, 90, 0)).native_marks().osc133);
        assert!(!mk(ShellKind::Bash, Version::new(5, 2, 0)).native_marks().osc133);
    }

    #[test]
    fn shell_de_l_environnement() {
        let env = vec![(OsString::from("SHELL"), OsString::from("/usr/bin/fish"))];
        let info = detect(OsStr::new(""), &env);
        assert_eq!(info.kind, ShellKind::Fish);
    }
}
