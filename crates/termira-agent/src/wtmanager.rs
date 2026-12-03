//! Worktree management: create/remove behind confirmation,
//! diff reading without confirmation (read-only, hardened git).

use crate::diff::{parse_diff, DiffLine, DiffStat};
use crate::guard::{authorize, Action, ActionKind, AuditLog, Confirm, Denied, Origin};
use crate::worktree::{create_cmd, diff_cmd, remove_cmd, status_cmd, GitRunner, WorktreeSpec};
use std::path::PathBuf;

#[derive(Debug, PartialEq, Eq)]
pub enum WtError {
    Invalid(String),
    Denied(Denied),
    Git(String),
}

pub struct WorktreeManager<R: GitRunner> {
    runner: R,
    pub audit: AuditLog,
}

impl<R: GitRunner> WorktreeManager<R> {
    pub fn new(runner: R) -> Self {
        WorktreeManager { runner, audit: AuditLog::default() }
    }

    pub fn runner(&self) -> &R {
        &self.runner
    }

    /// Creates the worktree and its branch; returns the directory created.
    pub fn create(
        &mut self,
        spec: &WorktreeSpec,
        origin: Origin,
        confirm: &mut dyn Confirm,
        now: u64,
    ) -> Result<PathBuf, WtError> {
        let cmd = create_cmd(spec).map_err(WtError::Invalid)?;
        let act = Action::new(ActionKind::WorktreeCreate, origin, cmd.display());
        authorize(&act, confirm, &mut self.audit, now).map_err(WtError::Denied)?;
        self.runner.run(&cmd).map_err(WtError::Git)?;
        spec.path().map_err(WtError::Invalid)
    }

    /// Removes the worktree (`force` requires its own, separate confirmation).
    pub fn remove(
        &mut self,
        spec: &WorktreeSpec,
        force: bool,
        origin: Origin,
        confirm: &mut dyn Confirm,
        now: u64,
    ) -> Result<(), WtError> {
        let cmd = remove_cmd(spec, force).map_err(WtError::Invalid)?;
        let kind = if force { ActionKind::WorktreeForceRemove } else { ActionKind::WorktreeRemove };
        let act = Action::new(kind, origin, cmd.display());
        authorize(&act, confirm, &mut self.audit, now).map_err(WtError::Denied)?;
        self.runner.run(&cmd).map(|_| ()).map_err(WtError::Git)
    }

    /// Diff of the worktree against HEAD.
    pub fn diff(&mut self, spec: &WorktreeSpec) -> Result<(Vec<DiffLine>, DiffStat), WtError> {
        let cmd = diff_cmd(spec).map_err(WtError::Invalid)?;
        let raw = self.runner.run(&cmd).map_err(WtError::Git)?;
        Ok(parse_diff(&raw))
    }

    /// Modified files (`git status --porcelain`), one string per line.
    pub fn status(&mut self, spec: &WorktreeSpec) -> Result<Vec<String>, WtError> {
        let cmd = status_cmd(spec).map_err(WtError::Invalid)?;
        let raw = self.runner.run(&cmd).map_err(WtError::Git)?;
        Ok(raw.lines().map(crate::text::strip_controls).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::{AutoDeny, Scripted};
    use crate::worktree::GitCommand;
    use std::collections::VecDeque;
    use std::path::Path;

    struct Fake {
        calls: Vec<GitCommand>,
        reply: Result<String, String>,
    }

    impl GitRunner for Fake {
        fn run(&mut self, cmd: &GitCommand) -> Result<String, String> {
            self.calls.push(cmd.clone());
            self.reply.clone()
        }
    }

    fn fake(reply: Result<String, String>) -> Fake {
        Fake { calls: vec![], reply }
    }

    fn spec() -> WorktreeSpec {
        WorktreeSpec::new(Path::new("/r/app"), "Task A", None)
    }

    fn yes(n: usize) -> Scripted {
        Scripted(VecDeque::from(vec![true; n]))
    }

    #[test]
    fn create_requires_confirmation() {
        let mut m = WorktreeManager::new(fake(Ok(String::new())));
        let r = m.create(&spec(), Origin::User, &mut AutoDeny, 1);
        assert_eq!(r, Err(WtError::Denied(Denied::NotConfirmed)));
        assert!(m.runner().calls.is_empty());
        assert_eq!(m.audit.len(), 1);
    }

    #[test]
    fn create_runs_git_after_yes() {
        let mut m = WorktreeManager::new(fake(Ok(String::new())));
        let p = m.create(&spec(), Origin::User, &mut yes(1), 1).unwrap();
        assert_eq!(p, PathBuf::from("/r/.termira-worktrees/app/task-a"));
        assert_eq!(m.runner().calls.len(), 1);
    }

    #[test]
    fn untrusted_origin_never_reaches_git() {
        let mut m = WorktreeManager::new(fake(Ok(String::new())));
        let r = m.create(&spec(), Origin::Untrusted, &mut yes(1), 1);
        assert_eq!(r, Err(WtError::Denied(Denied::ImplicitExecution)));
        assert!(m.runner().calls.is_empty());
    }

    #[test]
    fn git_failure_is_reported() {
        let mut m = WorktreeManager::new(fake(Err("fatal: already exists".into())));
        let r = m.create(&spec(), Origin::User, &mut yes(1), 1);
        assert_eq!(r, Err(WtError::Git("fatal: already exists".into())));
    }

    #[test]
    fn invalid_spec_does_not_prompt() {
        let mut m = WorktreeManager::new(fake(Ok(String::new())));
        let bad = WorktreeSpec::new(Path::new("/r/app"), "☃", None);
        let mut c = yes(1);
        assert!(matches!(m.create(&bad, Origin::User, &mut c, 1), Err(WtError::Invalid(_))));
        assert_eq!(c.0.len(), 1);
        assert!(m.audit.is_empty());
    }

    #[test]
    fn force_remove_is_audited_as_such() {
        let mut m = WorktreeManager::new(fake(Ok(String::new())));
        m.remove(&spec(), true, Origin::User, &mut yes(1), 3).unwrap();
        assert_eq!(m.audit.entries().next().unwrap().kind, ActionKind::WorktreeForceRemove);
        m.remove(&spec(), false, Origin::User, &mut yes(1), 4).unwrap();
        assert_eq!(m.audit.len(), 2);
    }

    #[test]
    fn diff_needs_no_confirmation() {
        let raw = "diff --git a/f b/f\n@@ -1 +1 @@\n-a\n+b\n";
        let mut m = WorktreeManager::new(fake(Ok(raw.into())));
        let (_, st) = m.diff(&spec()).unwrap();
        assert_eq!((st.files, st.added, st.deleted), (1, 1, 1));
        assert!(m.audit.is_empty());
    }

    #[test]
    fn status_lines() {
        let mut m = WorktreeManager::new(fake(Ok(" M src/a.rs\n?? new.txt\n".into())));
        assert_eq!(m.status(&spec()).unwrap(), [" M src/a.rs", "?? new.txt"]);
    }
}
