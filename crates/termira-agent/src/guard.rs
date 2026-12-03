//! Guardrails: never implicit execution, explicit confirmation,
//! audit log.
//!
//! Central rule: anything that comes from an agent's output or a hook
//! (origin [`Origin::Untrusted`]) is data. An action requested from
//! that origin is refused without even asking;
//! the user must start it again themselves (origin [`Origin::User`]), and
//! every action then goes through a confirmation.

use crate::text::{strip_controls, truncate_chars};
use std::collections::VecDeque;
use std::io::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Explicit user gesture (shortcut, menu, command).
    User,
    /// Agent output, OSC, `msg notice`, clipboard…
    Untrusted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    RunCommand,
    SendInput,
    WorktreeCreate,
    WorktreeRemove,
    WorktreeForceRemove,
}

impl ActionKind {
    pub fn id(self) -> &'static str {
        match self {
            ActionKind::RunCommand => "run-command",
            ActionKind::SendInput => "send-input",
            ActionKind::WorktreeCreate => "worktree-create",
            ActionKind::WorktreeRemove => "worktree-remove",
            ActionKind::WorktreeForceRemove => "worktree-force-remove",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub kind: ActionKind,
    pub origin: Origin,
    pub description: String,
}

impl Action {
    pub fn new(kind: ActionKind, origin: Origin, description: impl Into<String>) -> Self {
        Action { kind, origin, description: description.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// Action coming from untrusted content: never executed.
    ImplicitExecution,
    /// The user refused (or did not answer).
    NotConfirmed,
}

/// Confirmation request (dialog box, prompt on the terminal…).
pub trait Confirm {
    fn confirm(&mut self, prompt: &str) -> bool;
}

/// Always refuses (safe default when no interface is wired up).
pub struct AutoDeny;

impl Confirm for AutoDeny {
    fn confirm(&mut self, _: &str) -> bool {
        false
    }
}

/// Preprogrammed answers (tests, demo scripts).
pub struct Scripted(pub VecDeque<bool>);

impl Confirm for Scripted {
    fn confirm(&mut self, _: &str) -> bool {
        self.0.pop_front().unwrap_or(false)
    }
}

/// Interprets a typed answer: only y/yes/o/oui count as yes.
pub fn parse_answer(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "y" | "yes" | "o" | "oui")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub at_ms: u64,
    pub kind: ActionKind,
    pub origin: Origin,
    pub description: String,
    pub outcome: Result<(), Denied>,
}

impl AuditEntry {
    /// One line of text, with no control character.
    pub fn render(&self) -> String {
        let outcome = match self.outcome {
            Ok(()) => "allowed",
            Err(Denied::ImplicitExecution) => "denied(implicit)",
            Err(Denied::NotConfirmed) => "denied(not-confirmed)",
        };
        let origin = match self.origin {
            Origin::User => "user",
            Origin::Untrusted => "untrusted",
        };
        format!(
            "{} {} {} {} {:?}",
            self.at_ms,
            outcome,
            self.kind.id(),
            origin,
            truncate_chars(strip_controls(&self.description).trim(), 300)
        )
    }
}

#[derive(Debug)]
pub struct AuditLog {
    entries: VecDeque<AuditEntry>,
    cap: usize,
    /// Audit file (append-only, mode 0600): each decision is written there as well as kept in memory.
    sink: Option<std::fs::File>,
}

impl Default for AuditLog {
    fn default() -> Self {
        AuditLog { entries: VecDeque::new(), cap: 1000, sink: None }
    }
}

impl AuditLog {
    pub fn with_capacity(cap: usize) -> Self {
        AuditLog { entries: VecDeque::new(), cap: cap.max(1), sink: None }
    }

    /// Log that also writes each decision to `path` (created mode 0600, directory 0700, append-only).
    /// The write is best-effort: a disk error does not prevent acting, and memory remains the reference.
    pub fn with_file(path: &std::path::Path) -> io::Result<AuditLog> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
            }
        }
        let mut o = std::fs::OpenOptions::new();
        o.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        Ok(AuditLog { sink: Some(o.open(path)?), ..AuditLog::default() })
    }

    pub fn record(&mut self, e: AuditEntry) {
        if let Some(f) = self.sink.as_mut() {
            let _ = writeln!(f, "{}", e.render());
        }
        self.entries.push_back(e);
        while self.entries.len() > self.cap {
            self.entries.pop_front();
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &AuditEntry> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Writes the log (one line per entry); call it on a file
    /// opened for append. Nothing is sent anywhere else.
    pub fn write_to<W: Write>(&self, w: &mut W) -> io::Result<()> {
        for e in &self.entries {
            writeln!(w, "{}", e.render())?;
        }
        Ok(())
    }
}

/// Allows (or not) an action and logs the decision.
pub fn authorize(
    action: &Action,
    confirm: &mut dyn Confirm,
    audit: &mut AuditLog,
    now_ms: u64,
) -> Result<(), Denied> {
    let outcome = if action.origin == Origin::Untrusted {
        Err(Denied::ImplicitExecution)
    } else {
        let prompt = format!(
            "Confirm action \"{}\": {}?",
            action.kind.id(),
            truncate_chars(strip_controls(&action.description).trim(), 300)
        );
        if confirm.confirm(&prompt) {
            Ok(())
        } else {
            Err(Denied::NotConfirmed)
        }
    };
    audit.record(AuditEntry {
        at_ms: now_ms,
        kind: action.kind,
        origin: action.origin,
        description: action.description.clone(),
        outcome,
    });
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yes() -> Scripted {
        Scripted(VecDeque::from([true]))
    }

    #[test]
    fn untrusted_never_runs_even_if_user_would_say_yes() {
        let mut log = AuditLog::default();
        let a = Action::new(ActionKind::RunCommand, Origin::Untrusted, "rm -rf /");
        let mut c = yes();
        assert_eq!(authorize(&a, &mut c, &mut log, 1), Err(Denied::ImplicitExecution));
        // the confirmation was not even consumed
        assert_eq!(c.0.len(), 1);
        assert_eq!(log.len(), 1);
    }

    #[test]
    fn user_needs_confirmation() {
        let mut log = AuditLog::default();
        let a = Action::new(ActionKind::WorktreeCreate, Origin::User, "task-1");
        assert_eq!(authorize(&a, &mut yes(), &mut log, 1), Ok(()));
        assert_eq!(authorize(&a, &mut AutoDeny, &mut log, 2), Err(Denied::NotConfirmed));
        assert_eq!(log.len(), 2);
    }

    #[test]
    fn answers() {
        assert!(parse_answer(" Oui\n"));
        assert!(parse_answer("y"));
        assert!(!parse_answer(""));
        assert!(!parse_answer("peut-etre"));
        assert!(!parse_answer("yes please"));
    }

    #[test]
    fn audit_render_is_single_clean_line() {
        let mut log = AuditLog::default();
        let a = Action::new(ActionKind::SendInput, Origin::Untrusted, "x\x1b[2Jy\nz");
        let _ = authorize(&a, &mut AutoDeny, &mut log, 7);
        let line = log.entries().next().unwrap().render();
        assert!(!line.contains('\x1b') && !line.contains('\n'));
        assert!(line.starts_with("7 denied(implicit) send-input untrusted"));
    }

    #[test]
    fn audit_is_bounded_and_writable() {
        let mut log = AuditLog::with_capacity(2);
        for i in 0..5 {
            let a = Action::new(ActionKind::WorktreeRemove, Origin::User, format!("t{i}"));
            let _ = authorize(&a, &mut AutoDeny, &mut log, i);
        }
        assert_eq!(log.len(), 2);
        let mut buf = Vec::new();
        log.write_to(&mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert_eq!(s.lines().count(), 2);
        assert!(s.contains("t4") && !s.contains("t0"));
    }

    #[test]
    fn scripted_runs_out_as_denial() {
        let mut c = Scripted(VecDeque::new());
        assert!(!c.confirm("?"));
    }

    #[test]
    fn audit_file_gets_one_line_per_decision_and_is_private() {
        let dir = std::env::temp_dir().join(format!("termira-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("agent-audit.log");
        let mut log = AuditLog::with_file(&path).unwrap();
        struct Yes;
        impl Confirm for Yes {
            fn confirm(&mut self, _: &str) -> bool {
                true
            }
        }
        let act = Action { kind: ActionKind::WorktreeCreate, origin: Origin::User, description: "create\nfake".into() };
        authorize(&act, &mut Yes, &mut log, 1).unwrap();
        let act2 = Action { origin: Origin::Untrusted, ..act };
        assert!(authorize(&act2, &mut Yes, &mut log, 2).is_err());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2, "{text:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
