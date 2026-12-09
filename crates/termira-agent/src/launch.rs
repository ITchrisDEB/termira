//! Command-line agents that the context menu can start, and whether each one is installed.

use std::ffi::OsStr;
use std::path::Path;

use crate::state::AgentKind;

/// An agent the "Agent › Launch" menu offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Launcher {
    pub label: &'static str,
    /// Program name looked up in `PATH`; also the command that is run.
    pub command: &'static str,
    pub kind: AgentKind,
}

/// Built-in list. Agents without screen patterns are tracked as `Generic` (OSC notifications, silence timer).
/// Commands are those the vendors' install instructions put in `PATH`.
pub const LAUNCHERS: &[Launcher] = &[
    Launcher { label: "Claude Code", command: "claude", kind: AgentKind::ClaudeCode },
    Launcher { label: "Codex CLI", command: "codex", kind: AgentKind::Codex },
    Launcher { label: "Gemini CLI", command: "gemini", kind: AgentKind::Gemini },
    Launcher { label: "Antigravity CLI", command: "agy", kind: AgentKind::Generic },
    Launcher { label: "OpenCode", command: "opencode", kind: AgentKind::OpenCode },
    Launcher { label: "Aider", command: "aider", kind: AgentKind::Aider },
    Launcher { label: "GitHub Copilot CLI", command: "copilot", kind: AgentKind::Generic },
    Launcher { label: "Cursor Agent", command: "cursor-agent", kind: AgentKind::Generic },
    Launcher { label: "Kiro CLI", command: "kiro-cli", kind: AgentKind::Generic },
    Launcher { label: "Qwen Code", command: "qwen", kind: AgentKind::Generic },
    Launcher { label: "Amp", command: "amp", kind: AgentKind::Generic },
    Launcher { label: "Goose", command: "goose", kind: AgentKind::Generic },
    Launcher { label: "Crush", command: "crush", kind: AgentKind::Generic },
    Launcher { label: "Factory Droid", command: "droid", kind: AgentKind::Generic },
    Launcher { label: "Cline", command: "cline", kind: AgentKind::Generic },
    Launcher { label: "Augment (Auggie)", command: "auggie", kind: AgentKind::Generic },
    Launcher { label: "Kimi Code", command: "kimi", kind: AgentKind::Generic },
    Launcher { label: "Continue", command: "cn", kind: AgentKind::Generic },
    Launcher { label: "Qoder CLI", command: "qodercli", kind: AgentKind::Generic },
];

/// Where a launched agent opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    #[default]
    SplitRight,
    SplitDown,
    NewTab,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::SplitRight, Place::SplitDown, Place::NewTab];

    pub fn label(self) -> &'static str {
        match self {
            Place::SplitRight => "Split right",
            Place::SplitDown => "Split down",
            Place::NewTab => "New tab",
        }
    }
}

/// Is `cmd` an executable file in one of the directories of `path` (a `PATH` value)? Nothing is run.
pub fn in_path(cmd: &str, path: &OsStr) -> bool {
    which(cmd, path).is_some()
}

/// Full path of the first executable `cmd` found in `path`.
pub fn which(cmd: &str, path: &OsStr) -> Option<std::path::PathBuf> {
    if cmd.is_empty() || cmd.contains('/') {
        return None;
    }
    std::env::split_paths(path).map(|d| d.join(cmd)).find(|p| is_executable(p))
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(windows)]
fn is_executable(p: &Path) -> bool {
    ["exe", "cmd", "bat"].iter().any(|e| p.with_extension(e).is_file())
}

/// Environment variables naming a directory of programs (`VAR`, sub-directory to add), as package managers and installers
/// document them. Nothing else is assumed about where programs live.
pub const BIN_VARS: &[(&str, &str)] = &[
    ("HOMEBREW_PREFIX", "bin"),
    ("XDG_BIN_HOME", ""),
    ("XDG_BIN_DIR", ""),
    ("UV_TOOL_BIN_DIR", ""),
    ("PIPX_BIN_DIR", ""),
    ("CARGO_HOME", "bin"),
    ("BUN_INSTALL", "bin"),
    ("PNPM_HOME", ""),
    ("VOLTA_HOME", "bin"),
    ("NPM_CONFIG_PREFIX", "bin"),
    ("npm_config_prefix", "bin"),
    ("GOBIN", ""),
    ("GOPATH", "bin"),
    ("OPENCODE_INSTALL_DIR", ""),
    ("AMP_HOME", "bin"),
    ("GOOSE_BIN_DIR", ""),
];

/// Directories searched for agents, in order, without duplicates: the `PATH` of the user's login shell (what a terminal
/// they open would have: Homebrew, nvm, mise… set up in their shell files), then termira's own `PATH`, then the directories
/// named by [`BIN_VARS`] in either environment, then `$HOME/.local/bin` (the XDG default of `XDG_BIN_HOME`, where most
/// standalone installers write).
pub fn search_path(own: &dyn Fn(&str) -> Option<std::ffi::OsString>, login: Option<&LoginEnv>, home: Option<&Path>) -> std::ffi::OsString {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    let mut add = |d: std::path::PathBuf| {
        if d.is_absolute() && !dirs.contains(&d) {
            dirs.push(d);
        }
    };
    let lookup = |k: &str| -> Vec<std::ffi::OsString> {
        let mut v: Vec<std::ffi::OsString> = login.and_then(|l| l.get(k)).map(std::ffi::OsString::from).into_iter().collect();
        v.extend(own(k).filter(|s| !s.is_empty()));
        v
    };
    for p in lookup("PATH") {
        std::env::split_paths(&p).for_each(&mut add);
    }
    for (var, sub) in BIN_VARS {
        for v in lookup(var) {
            // `GOPATH` may list several directories.
            for d in std::env::split_paths(&v) {
                add(if sub.is_empty() { d } else { d.join(sub) });
            }
        }
    }
    if let Some(h) = home {
        add(h.join(".local/bin"));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// Variables of the user's login shell (`KEY=VALUE` lines printed by `env`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoginEnv(Vec<(String, String)>);

impl LoginEnv {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    /// Reads what the shell printed between the two markers: whatever the shell files print around it is ignored.
    pub fn parse(out: &str) -> Option<LoginEnv> {
        let body = out.split_once(START)?.1.split_once(END)?.0;
        Some(LoginEnv(body.lines().filter_map(|l| l.split_once('=')).filter(|(k, _)| !k.is_empty() && !k.contains(' ')).map(|(k, v)| (k.to_string(), v.to_string())).collect()))
    }
}

const START: &str = "__TERMIRA_ENV_START__";
const END: &str = "__TERMIRA_ENV_END__";

/// Runs `shell -l -i -c 'echo START; env; echo END'` (stdin closed, at most `timeout`) and reads its variables. `None` when
/// the shell is missing, fails, or takes too long (a shell file waiting for input, for instance): then only termira's own
/// environment is searched.
pub fn read_login_env(shell: &Path, timeout: std::time::Duration) -> Option<LoginEnv> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(shell)
        .args(["-l", "-i", "-c", &format!("echo {START}; env; echo {END}")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        let _ = tx.send(s);
    });
    let text = rx.recv_timeout(timeout).ok();
    let _ = child.kill();
    let _ = child.wait();
    LoginEnv::parse(&text?)
}

static LOGIN_ENV: std::sync::OnceLock<Option<LoginEnv>> = std::sync::OnceLock::new();

/// Starts reading the login shell's environment in the background, once per process (`$SHELL`, Unix only).
pub fn start_login_env() {
    #[cfg(unix)]
    std::thread::spawn(|| {
        LOGIN_ENV.get_or_init(|| std::env::var_os("SHELL").and_then(|s| read_login_env(Path::new(&s), std::time::Duration::from_secs(5))));
    });
}

/// The login shell's environment once read (`None` while it is being read, or when it could not be).
pub fn login_env() -> Option<&'static LoginEnv> {
    LOGIN_ENV.get().and_then(Option::as_ref)
}

/// Agents of [`LAUNCHERS`] found in `path`, with the full path of their program.
pub fn installed(path: &OsStr) -> Vec<(&'static Launcher, std::path::PathBuf)> {
    LAUNCHERS.iter().filter_map(|l| which(l.command, path).map(|p| (l, p))).collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn launchers_have_distinct_commands() {
        let mut c: Vec<_> = LAUNCHERS.iter().map(|l| l.command).collect();
        c.sort_unstable();
        c.dedup();
        assert_eq!(c.len(), LAUNCHERS.len());
        for l in LAUNCHERS.iter().filter(|l| l.kind != AgentKind::Generic) {
            assert_eq!(AgentKind::detect(l.command), Some(l.kind), "{}", l.command);
        }
    }

    #[test]
    fn in_path_needs_an_executable_file() {
        let dir = std::env::temp_dir().join(format!("termira-launch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let exe = dir.join("claude");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("codex"), "").unwrap(); // not executable
        let path = std::env::join_paths([dir.join("missing"), dir.clone()]).unwrap();
        assert!(in_path("claude", &path));
        assert_eq!(which("claude", &path), Some(exe.clone()));
        assert!(!in_path("codex", &path));
        assert!(!in_path("sub", &path));
        assert!(!in_path("gemini", &path));
        assert!(!in_path("../claude", &path));
        assert!(!in_path("", &path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn search_path_uses_the_login_shell_and_generic_variables() {
        let home = Path::new("/home/u");
        let login = LoginEnv::parse("motd noise\n__TERMIRA_ENV_START__\nPATH=/home/linuxbrew/.linuxbrew/bin:/usr/bin\nHOMEBREW_PREFIX=/home/linuxbrew/.linuxbrew\nNOT A VAR\n__TERMIRA_ENV_END__\nbye\n").unwrap();
        let own = |k: &str| match k {
            "PATH" => Some("/usr/bin:/opt/x".into()),
            "CARGO_HOME" => Some("/c".into()),
            "GOPATH" => Some("/g1:/g2".into()),
            "PNPM_HOME" => Some("relative/dir".into()),
            _ => None,
        };
        let p = search_path(&own, Some(&login), Some(home));
        let dirs: Vec<_> = std::env::split_paths(&p).collect();
        let want: Vec<&Path> = ["/home/linuxbrew/.linuxbrew/bin", "/usr/bin", "/opt/x", "/c/bin", "/g1/bin", "/g2/bin", "/home/u/.local/bin"].iter().map(Path::new).collect();
        assert_eq!(dirs, want, "login PATH first, no duplicate, relative directories ignored");
        let none = |_: &str| None;
        assert!(search_path(&none, None, None).is_empty());
        assert_eq!(LoginEnv::parse("no markers"), None);
        assert_eq!(login.get("HOMEBREW_PREFIX"), Some("/home/linuxbrew/.linuxbrew"));
    }

    #[test]
    fn login_env_comes_from_the_shell_with_a_timeout() {
        let dir = std::env::temp_dir().join(format!("termira-login-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A fake shell: prints noise, then runs the `-c` script with sh.
        let sh = dir.join("fakesh");
        std::fs::write(&sh, "#!/bin/sh\necho hello from rc\nfor a; do s=$a; done\nexec env FOO=bar /bin/sh -c \"$s\"\n").unwrap();
        std::fs::set_permissions(&sh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = read_login_env(&sh, std::time::Duration::from_secs(5)).unwrap();
        assert!(e.get("PATH").is_some());
        assert_eq!(e.get("FOO"), Some("bar"));
        let slow = dir.join("slowsh");
        std::fs::write(&slow, "#!/bin/sh\nsleep 5\n").unwrap();
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = std::time::Instant::now();
        assert_eq!(read_login_env(&slow, std::time::Duration::from_millis(200)), None);
        assert!(t.elapsed() < std::time::Duration::from_secs(3));
        assert_eq!(read_login_env(&dir.join("missing"), std::time::Duration::from_secs(1)), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn installed_lists_only_what_is_found() {
        let dir = std::env::temp_dir().join(format!("termira-inst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for c in ["kiro-cli", "claude"] {
            std::fs::write(dir.join(c), "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(dir.join(c), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let found: Vec<&str> = installed(dir.as_os_str()).iter().map(|(l, _)| l.command).collect();
        assert_eq!(found, ["claude", "kiro-cli"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
