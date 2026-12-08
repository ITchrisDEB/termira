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
pub const LAUNCHERS: &[Launcher] = &[
    Launcher { label: "Claude Code", command: "claude", kind: AgentKind::ClaudeCode },
    Launcher { label: "Codex CLI", command: "codex", kind: AgentKind::Codex },
    Launcher { label: "Gemini CLI", command: "gemini", kind: AgentKind::Gemini },
    Launcher { label: "OpenCode", command: "opencode", kind: AgentKind::OpenCode },
    Launcher { label: "Aider", command: "aider", kind: AgentKind::Aider },
    Launcher { label: "GitHub Copilot CLI", command: "copilot", kind: AgentKind::Generic },
    Launcher { label: "Cursor Agent", command: "cursor-agent", kind: AgentKind::Generic },
    Launcher { label: "Qwen Code", command: "qwen", kind: AgentKind::Generic },
    Launcher { label: "Amp", command: "amp", kind: AgentKind::Generic },
    Launcher { label: "Goose", command: "goose", kind: AgentKind::Generic },
    Launcher { label: "Crush", command: "crush", kind: AgentKind::Generic },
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

/// `PATH` plus the usual per-user install directories that a desktop session often leaves out
/// (`~/.local/bin`, `~/.cargo/bin`, `~/.npm-global/bin`, `~/.opencode/bin`, `~/.bun/bin`).
pub fn search_path(path: Option<&OsStr>, home: Option<&Path>) -> std::ffi::OsString {
    let mut dirs: Vec<std::path::PathBuf> = path.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    if let Some(h) = home {
        for d in [".local/bin", ".cargo/bin", ".npm-global/bin", ".opencode/bin", ".bun/bin"] {
            let d = h.join(d);
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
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
    fn search_path_adds_user_dirs_once() {
        let home = Path::new("/home/u");
        let p = search_path(Some(OsStr::new("/usr/bin:/home/u/.local/bin")), Some(home));
        let dirs: Vec<_> = std::env::split_paths(&p).collect();
        assert_eq!(dirs[0], Path::new("/usr/bin"));
        assert_eq!(dirs.iter().filter(|d| d.ends_with(".local/bin")).count(), 1);
        assert!(dirs.contains(&home.join(".opencode/bin")));
        assert_eq!(std::env::split_paths(&search_path(None, None)).count(), 1);
    }
}
