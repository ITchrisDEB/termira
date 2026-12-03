//! `prepare`: turns (shell, arguments, environment) into a launch plan.

use crate::config::ShellIntegrationConfig;
use crate::detect::{detect, ShellInfo};
use crate::inject::{run, Ctx, Injection};
use crate::terminfo;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

/// What to launch, and what to delete afterwards.
#[derive(Debug)]
pub struct SpawnPlan {
    /// Program, then arguments.
    pub argv: Vec<OsString>,
    /// Variables to add to the shell environment (on top of the process environment).
    pub env: Vec<(OsString, OsString)>,
    /// Temporary files and directories to remove when the shell has finished.
    pub cleanup: Vec<PathBuf>,
    pub shell: ShellInfo,
    pub injection: Injection,
}

impl SpawnPlan {
    /// Removes temporary files (idempotent; also called on `Drop`). Call AFTER the shell
    /// has exited: zsh and fish reread some files during the session.
    pub fn cleanup(&mut self) {
        for p in self.cleanup.drain(..) {
            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        }
    }

    /// Message to show the user (fallback, partial injection, or failure), if any.
    pub fn notice(&self) -> Option<&str> {
        match &self.injection {
            Injection::Unsupported(m) | Injection::Partial(m) | Injection::Failed(m) => Some(m),
            _ => None,
        }
    }
}

impl Drop for SpawnPlan {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// [`prepare_with`] with the default configuration.
pub fn prepare(shell_program: &OsStr, args: &[OsString], env: &[(OsString, OsString)]) -> SpawnPlan {
    prepare_with(&ShellIntegrationConfig::default(), shell_program, args, env)
}

/// Prepares the launch. Empty `shell_program`: `$SHELL`. `env`: extra variables requested by
/// the caller (they are applied before ours for variables the caller sets itself, except injection variables).
pub fn prepare_with(cfg: &ShellIntegrationConfig, shell_program: &OsStr, args: &[OsString], env: &[(OsString, OsString)]) -> SpawnPlan {
    let info = detect(shell_program, env);
    let mut out_env: Vec<(OsString, OsString)> = Vec::new();
    if cfg.set_env {
        let term = cfg.term.clone().unwrap_or_else(|| {
            if terminfo::is_installed(terminfo::TERM_NAME) { terminfo::TERM_NAME.into() } else { "xterm-256color".into() }
        });
        out_env.push(("TERM".into(), term.into()));
        out_env.push(("COLORTERM".into(), "truecolor".into()));
        out_env.push(("TERM_PROGRAM".into(), "termira".into()));
        out_env.push(("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into()));
    }
    let mut argv = vec![info.program.clone().into_os_string()];
    let mut cleanup = Vec::new();
    let injection;
    if !info.kind.is_supported() {
        argv.extend(args.iter().cloned());
        injection = Injection::Unsupported(info.kind.fallback_message().unwrap_or_default());
    } else if !cfg.allows(info.kind) {
        argv.extend(args.iter().cloned());
        injection = Injection::Disabled;
    } else {
        let mut ctx = Ctx::new(&info, cfg, args, env);
        match run(&mut ctx) {
            Ok(inj @ (Injection::Active | Injection::Partial(_))) => {
                argv.extend(ctx.args.iter().cloned());
                out_env.extend(ctx.set_env.iter().cloned());
                cleanup = std::mem::take(&mut ctx.cleanup);
                injection = inj;
            }
            Ok(other) => {
                argv.extend(args.iter().cloned());
                cleanup = std::mem::take(&mut ctx.cleanup);
                injection = other;
            }
            Err(e) => {
                argv.extend(args.iter().cloned());
                cleanup = std::mem::take(&mut ctx.cleanup);
                injection = Injection::Failed(format!("shell integration not injected: {e}"));
            }
        }
    }
    // Variables explicitly supplied by the caller win, except injection variables.
    let mut final_env = env.to_vec();
    for (k, v) in out_env {
        if !is_injection_var(&k) && final_env.iter().any(|(ek, _)| *ek == k) {
            continue;
        }
        final_env.retain(|(ek, _)| *ek != k);
        final_env.push((k, v));
    }
    SpawnPlan { argv, env: final_env, cleanup, shell: info, injection }
}

fn is_ours(k: &OsStr) -> bool {
    k.to_string_lossy().starts_with("TERMIRA_")
}

fn is_injection_var(k: &OsStr) -> bool {
    is_ours(k) || matches!(k.to_string_lossy().as_ref(), "ZDOTDIR" | "XDG_DATA_DIRS")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> OsString {
        s.into()
    }

    #[test]
    fn dash_replie_avec_message() {
        let p = prepare(OsStr::new("/bin/dash"), &[os("-i")], &[]);
        assert_eq!(p.argv, [os("/bin/dash"), os("-i")]);
        assert!(p.notice().unwrap().contains("dash"));
        assert!(p.cleanup.is_empty());
    }

    #[test]
    fn variables_de_terminal_coherentes() {
        let p = prepare(OsStr::new("/bin/dash"), &[], &[]);
        let get = |k: &str| p.env.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.to_string_lossy().into_owned());
        assert_eq!(get("COLORTERM").as_deref(), Some("truecolor"));
        assert_eq!(get("TERM_PROGRAM").as_deref(), Some("termira"));
        assert_eq!(get("TERM_PROGRAM_VERSION").as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert!(matches!(get("TERM").as_deref(), Some("termira" | "xterm-256color")));
    }

    #[test]
    fn desactivable() {
        let cfg = ShellIntegrationConfig { enabled: false, set_env: false, ..Default::default() };
        let p = prepare_with(&cfg, OsStr::new("bash"), &[], &[]);
        assert_eq!(p.injection, Injection::Disabled);
        assert_eq!(p.argv, [os("bash")]);
        assert!(p.env.is_empty());
    }

    #[test]
    fn commande_directe_non_injectee() {
        let p = prepare(OsStr::new("bash"), &[os("-c"), os("echo hi")], &[]);
        assert!(matches!(p.injection, Injection::Skipped(_)));
        assert_eq!(p.argv.len(), 3);
    }

    #[test]
    fn bash_rcfile_puis_nettoyage() {
        let mut p = prepare(OsStr::new("bash"), &[], &[]);
        assert_eq!(p.injection, Injection::Active);
        assert_eq!(p.argv[1], os("--rcfile"));
        let rc = PathBuf::from(&p.argv[2]);
        assert!(std::fs::read_to_string(&rc).unwrap().contains(".bashrc"));
        p.cleanup();
        assert!(!rc.exists());
    }
}
