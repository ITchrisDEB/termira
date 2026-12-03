//! Per-task git worktree model (optional). This module builds the
//! `git` commands (no shell, separate arguments); execution goes through
//! [`GitRunner`] and happens only after confirmation (see [`crate::wtmanager`]).

use std::path::{Path, PathBuf};
use std::process::Command;

/// Safe branch/directory name derived from a task title.
pub fn slug(task: &str) -> Result<String, String> {
    let mut out = String::new();
    for c in task.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let s: String = out.trim_matches('-').chars().take(40).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        Err("task title has no usable character".into())
    } else {
        Ok(s)
    }
}

/// Acceptable base reference (branch, tag, SHA): no option, no space.
pub fn valid_base(b: &str) -> bool {
    !b.is_empty()
        && !b.starts_with('-')
        && !b.contains("..")
        && b.len() <= 100
        && b.chars().all(|c| c.is_ascii_alphanumeric() || "._/@-".contains(c))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeSpec {
    pub repo: PathBuf,
    pub task: String,
    pub base: Option<String>,
    /// Directory that holds the worktrees (outside the repository).
    pub root: PathBuf,
}

/// Default directory: `<parent of the repository>/.termira-worktrees/<repository name>`.
pub fn default_root(repo: &Path) -> PathBuf {
    let name = repo.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    repo.parent().unwrap_or(repo).join(".termira-worktrees").join(name)
}

impl WorktreeSpec {
    pub fn new(repo: &Path, task: &str, base: Option<&str>) -> Self {
        WorktreeSpec {
            repo: repo.to_path_buf(),
            task: task.to_string(),
            base: base.map(str::to_string),
            root: default_root(repo),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        slug(&self.task)?;
        if let Some(b) = &self.base {
            if !valid_base(b) {
                return Err(format!("base reference rejected: {b:?}"));
            }
        }
        Ok(())
    }

    pub fn branch(&self) -> Result<String, String> {
        Ok(format!("termira-agent/{}", slug(&self.task)?))
    }

    pub fn path(&self) -> Result<PathBuf, String> {
        Ok(self.root.join(slug(&self.task)?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommand {
    pub cwd: PathBuf,
    pub args: Vec<String>,
}

impl GitCommand {
    pub fn new(cwd: &Path, args: &[&str]) -> Self {
        GitCommand { cwd: cwd.to_path_buf(), args: args.iter().map(|s| s.to_string()).collect() }
    }

    /// Text shown in the confirmation and the log (never executed as-is).
    pub fn display(&self) -> String {
        format!("git {} (in {})", self.args.join(" "), self.cwd.display())
    }
}

pub fn create_cmd(spec: &WorktreeSpec) -> Result<GitCommand, String> {
    spec.validate()?;
    let path = spec.path()?;
    let mut c = GitCommand::new(&spec.repo, &["worktree", "add", "-b"]);
    c.args.push(spec.branch()?);
    c.args.push(path.to_string_lossy().into_owned());
    if let Some(b) = &spec.base {
        c.args.push(b.clone());
    }
    Ok(c)
}

pub fn remove_cmd(spec: &WorktreeSpec, force: bool) -> Result<GitCommand, String> {
    spec.validate()?;
    let mut c = GitCommand::new(&spec.repo, &["worktree", "remove"]);
    if force {
        c.args.push("--force".into());
    }
    c.args.push(spec.path()?.to_string_lossy().into_owned());
    Ok(c)
}

/// Diff of the worktree against `HEAD`, with no pager, color, external program,
/// or conversion filter (a hostile repository cannot launch code).
pub fn diff_cmd(spec: &WorktreeSpec) -> Result<GitCommand, String> {
    spec.validate()?;
    Ok(GitCommand::new(
        &spec.path()?,
        &["--no-pager", "diff", "--no-color", "--no-ext-diff", "--no-textconv", "HEAD"],
    ))
}

pub fn status_cmd(spec: &WorktreeSpec) -> Result<GitCommand, String> {
    spec.validate()?;
    Ok(GitCommand::new(&spec.path()?, &["--no-pager", "status", "--porcelain=v1"]))
}

pub trait GitRunner {
    fn run(&mut self, cmd: &GitCommand) -> Result<String, String>;
}

/// Runs the real `git` (no shell).
pub struct SystemGit;

impl GitRunner for SystemGit {
    fn run(&mut self, cmd: &GitCommand) -> Result<String, String> {
        let out = Command::new("git")
            .args(&cmd.args)
            .current_dir(&cmd.cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .map_err(|e| format!("git not found or unreadable: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Fix the bug #42 !").unwrap(), "fix-the-bug-42");
        assert_eq!(slug("--rm -rf").unwrap(), "rm-rf");
        assert_eq!(slug("../../etc").unwrap(), "etc");
        assert!(slug("éè ☃").is_err());
        assert_eq!(slug(&"a".repeat(80)).unwrap().len(), 40);
    }

    #[test]
    fn base_validation() {
        assert!(valid_base("main"));
        assert!(valid_base("origin/feature-1.2"));
        assert!(!valid_base("--upload-pack=x"));
        assert!(!valid_base("a b"));
        assert!(!valid_base("a..b"));
        assert!(!valid_base(""));
        assert!(!valid_base("a;b"));
    }

    #[test]
    fn default_root_is_outside_repo() {
        assert_eq!(
            default_root(Path::new("/home/u/projets/app")),
            PathBuf::from("/home/u/projets/.termira-worktrees/app")
        );
    }

    #[test]
    fn create_command() {
        let s = WorktreeSpec::new(Path::new("/r/app"), "Add API", Some("main"));
        let c = create_cmd(&s).unwrap();
        assert_eq!(c.cwd, PathBuf::from("/r/app"));
        assert_eq!(
            c.args,
            ["worktree", "add", "-b", "termira-agent/add-api", "/r/.termira-worktrees/app/add-api", "main"]
        );
        assert!(c.display().starts_with("git worktree add"));
    }

    #[test]
    fn create_without_base_and_bad_base() {
        let s = WorktreeSpec::new(Path::new("/r/app"), "t", None);
        assert_eq!(create_cmd(&s).unwrap().args.len(), 5);
        let bad = WorktreeSpec::new(Path::new("/r/app"), "t", Some("-x"));
        assert!(create_cmd(&bad).is_err());
    }

    #[test]
    fn remove_and_force() {
        let s = WorktreeSpec::new(Path::new("/r/app"), "t", None);
        assert_eq!(remove_cmd(&s, false).unwrap().args[..2], ["worktree", "remove"]);
        assert!(!remove_cmd(&s, false).unwrap().args.contains(&"--force".to_string()));
        assert!(remove_cmd(&s, true).unwrap().args.contains(&"--force".to_string()));
    }

    #[test]
    fn diff_command_is_hardened() {
        let s = WorktreeSpec::new(Path::new("/r/app"), "t", None);
        let c = diff_cmd(&s).unwrap();
        assert!(c.args.contains(&"--no-ext-diff".to_string()));
        assert!(c.args.contains(&"--no-textconv".to_string()));
        assert_eq!(c.cwd, PathBuf::from("/r/.termira-worktrees/app/t"));
    }
}
