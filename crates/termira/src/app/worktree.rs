//! Git worktrees per task (optional action, see `termira_agent::wtmanager`): create and remove behind a confirmation that shows the
//! exact command, read the diff without confirmation (read-only, hardened git). No shell is used for git.

use std::path::{Path, PathBuf};

use termira_agent::diff::render;
use termira_agent::guard::{Confirm, Origin};
use termira_agent::worktree::{create_cmd, remove_cmd, slug, GitCommand, GitRunner, SystemGit, WorktreeSpec};
use termira_agent::wtmanager::{WorktreeManager, WtError};

use super::{App, SpawnReq};
use crate::ui::{Overlay, Pending, PromptKind};

/// The user has already confirmed in the overlay, with the exact command in view.
struct Confirmed;

impl Confirm for Confirmed {
    fn confirm(&mut self, _: &str) -> bool {
        true
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn explain(e: WtError) -> String {
    match e {
        WtError::Invalid(m) => format!("Invalid worktree request: {m}"),
        WtError::Denied(d) => format!("Refused: {d:?}"),
        WtError::Git(m) => format!("git: {}", m.lines().next().unwrap_or("failed")),
    }
}

/// Root of the repository that contains `cwd`.
fn toplevel(cwd: &Path) -> Result<PathBuf, String> {
    let out = SystemGit.run(&GitCommand::new(cwd, &["rev-parse", "--show-toplevel"]))?;
    let p = out.trim();
    if p.is_empty() { Err("not inside a git repository".into()) } else { Ok(PathBuf::from(p)) }
}

/// If `cwd` is in a worktree we created (`<repo>/../.termira-worktrees/<repo>/<task>`), the original repository and the task.
pub(crate) fn worktree_of(cwd: &Path) -> Option<(PathBuf, String)> {
    for anc in cwd.ancestors() {
        let task_dir = anc;
        let repo_dir = task_dir.parent()?;
        let marker = repo_dir.parent()?;
        if marker.file_name().is_some_and(|n| n == ".termira-worktrees") {
            let repo = marker.parent()?.join(repo_dir.file_name()?);
            let task = task_dir.file_name()?.to_string_lossy().into_owned();
            return Some((repo, task));
        }
    }
    None
}

impl App {
    fn pane_dir(&self) -> Option<PathBuf> {
        let id = self.focused_id()?;
        self.panes.get(&id)?.session.cwd()
    }

    /// `agent-worktree-new`: asks for the task name.
    pub(crate) fn worktree_prompt(&mut self) {
        self.overlay = Overlay::Prompt { label: "New git worktree for task:".into(), text: String::new(), kind: PromptKind::Worktree, back: 0 };
        self.request_redraw();
    }

    /// Entered name: shows the exact command and asks for confirmation.
    pub(crate) fn worktree_confirm(&mut self, task: &str) {
        if task.is_empty() {
            return;
        }
        if let Err(e) = slug(task) {
            return self.toast(format!("Invalid task name: {e}"));
        }
        let Some(dir) = self.pane_dir() else { return self.toast("This pane has no working directory") };
        let repo = match toplevel(&dir) {
            Ok(r) => r,
            Err(e) => return self.toast(e),
        };
        let spec = WorktreeSpec::new(&repo, task, None);
        let cmd = match create_cmd(&spec) {
            Ok(c) => c,
            Err(e) => return self.toast(e),
        };
        self.overlay = Overlay::Confirm { message: format!("Create this git worktree?\n\n{}", cmd.display()), then: Pending::WorktreeCreate(repo, task.to_string()) };
        self.request_redraw();
    }

    pub(crate) fn worktree_create(&mut self, repo: &Path, task: &str) {
        let spec = WorktreeSpec::new(repo, task, None);
        let mut mgr = manager();
        match mgr.create(&spec, Origin::User, &mut Confirmed, now()) {
            Ok(path) => {
                self.toast(format!("Worktree created: {}", path.display()));
                self.new_tab(SpawnReq { cwd: Some(path), ..Default::default() });
            }
            Err(e) => self.toast(explain(e)),
        }
    }

    /// `agent-worktree-diff`: the pane's worktree diff against HEAD, in a new tab (pager), read-only.
    pub(crate) fn worktree_diff(&mut self) {
        let Some(dir) = self.pane_dir() else { return self.toast("This pane has no working directory") };
        let Some((repo, task)) = worktree_of(&dir) else { return self.toast("This pane is not in a worktree created by agent-worktree-new") };
        let spec = WorktreeSpec::new(&repo, &task, None);
        let mut mgr = manager();
        let (lines, stat) = match mgr.diff(&spec) {
            Ok(r) => r,
            Err(e) => return self.toast(explain(e)),
        };
        if lines.is_empty() {
            return self.toast("No changes against HEAD");
        }
        // The text comes from a repository: strip control characters before showing it.
        let text: String = format!("{}\n\n{}", stat.summary(), render(&lines, 20_000)).chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
        let file = termira_config::state_dir().join(format!("worktree-diff-{}-{}.txt", std::process::id(), now()));
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&file, text) {
            return self.toast(format!("Cannot write the diff: {e}"));
        }
        let q = crate::clipboard::shell_quote(&file.display().to_string());
        self.new_tab(SpawnReq {
            argv: Some(vec!["sh".into(), "-c".into(), format!("less -R {q} || cat {q}; rm -f {q}")]),
            title: Some(format!("diff: {task}")),
            persistent: Some(false),
            ..Default::default()
        });
    }

    /// `agent-worktree-remove`: confirmation with the exact command.
    pub(crate) fn worktree_remove_ask(&mut self) {
        let Some(dir) = self.pane_dir() else { return self.toast("This pane has no working directory") };
        let Some((repo, task)) = worktree_of(&dir) else { return self.toast("This pane is not in a worktree created by agent-worktree-new") };
        let spec = WorktreeSpec::new(&repo, &task, None);
        let cmd = match remove_cmd(&spec, false) {
            Ok(c) => c,
            Err(e) => return self.toast(e),
        };
        self.overlay = Overlay::Confirm { message: format!("Remove this git worktree?\n\n{}", cmd.display()), then: Pending::WorktreeRemove(repo, task) };
        self.request_redraw();
    }

    pub(crate) fn worktree_remove(&mut self, repo: &Path, task: &str) {
        let spec = WorktreeSpec::new(repo, task, None);
        let mut mgr = manager();
        match mgr.remove(&spec, false, Origin::User, &mut Confirmed, now()) {
            Ok(()) => self.toast(format!("Worktree removed: {task}")),
            Err(e) => self.toast(explain(e)),
        }
    }
}

/// Worktree manager whose audit log is also written to disk (`$XDG_STATE_HOME/termira/agent-audit.log`, 0600).
fn manager() -> WorktreeManager<SystemGit> {
    let mut m = WorktreeManager::new(SystemGit);
    if let Ok(log) = termira_agent::guard::AuditLog::with_file(&termira_config::state_dir().join("agent-audit.log")) {
        m.audit = log;
    }
    m
}

#[cfg(test)]
mod tests {
    use super::worktree_of;
    use std::path::{Path, PathBuf};

    #[test]
    fn retrouve_le_depot_et_la_tache_depuis_le_worktree_ou_un_sous_dossier() {
        let w = Path::new("/home/u/projets/.termira-worktrees/app/ajout-api");
        assert_eq!(worktree_of(w), Some((PathBuf::from("/home/u/projets/app"), "ajout-api".to_string())));
        assert_eq!(worktree_of(&w.join("src/deep")), Some((PathBuf::from("/home/u/projets/app"), "ajout-api".to_string())));
        assert_eq!(worktree_of(Path::new("/home/u/projets/app")), None);
        assert_eq!(worktree_of(Path::new("/")), None);
    }

    fn git(dir: &Path, args: &[&str]) {
        let st = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .expect("git");
        assert!(st.success(), "git {args:?}");
    }

    /// Full cycle with a real repository: create (branch `termira-agent/…`), modify, diff, removal refused while the worktree is dirty.
    #[test]
    fn cycle_complet_dans_un_vrai_depot() {
        use super::{toplevel, Confirmed};
        use termira_agent::guard::Origin;
        use termira_agent::worktree::{SystemGit, WorktreeSpec};
        use termira_agent::wtmanager::WorktreeManager;
        if std::process::Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let base = std::env::temp_dir().join(format!("termira-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("app");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "un\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        let repo = std::fs::canonicalize(&repo).unwrap();
        assert_eq!(toplevel(&repo.join("")).unwrap(), repo);

        let spec = WorktreeSpec::new(&repo, "Ajout API", None);
        let mut mgr = WorktreeManager::new(SystemGit);
        let path = mgr.create(&spec, Origin::User, &mut Confirmed, 1).unwrap();
        assert!(path.join("a.txt").exists());
        assert_eq!(worktree_of(&path), Some((repo.clone(), "ajout-api".to_string())));
        // With no change: empty diff.
        assert!(mgr.diff(&spec).unwrap().0.is_empty());
        std::fs::write(path.join("a.txt"), "un\ndeux\n").unwrap();
        let (lines, stat) = mgr.diff(&spec).unwrap();
        assert!(!lines.is_empty() && stat.summary().contains('1'), "{:?}", stat.summary());
        // `git worktree remove` refuses a dirty worktree (without --force): the error comes from git.
        assert!(mgr.remove(&spec, false, Origin::User, &mut Confirmed, 2).is_err());
        git(&path, &["checkout", "--", "a.txt"]);
        mgr.remove(&spec, false, Origin::User, &mut Confirmed, 3).unwrap();
        assert!(!path.exists());
        // Audit log: one line per decision.
        assert!(mgr.audit.len() >= 2);
        let _ = std::fs::remove_dir_all(&base);
    }
}
