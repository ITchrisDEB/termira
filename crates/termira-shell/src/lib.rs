//! Shell integration for termira: shell detection, automatic injection of scripts that emit
//! OSC 133 (prompt marks) and OSC 7 (current directory) without modifying `~/.bashrc`, `~/.zshrc`, or `config.fish`,
//! the `termira` terminfo, and SSH bootstrap.
//!
//! Entry point: [`prepare`] returns a [`SpawnPlan`] (argv, environment, temporary files to clean up).

pub mod config;
pub mod detect;
mod inject;
pub mod plan;
pub mod scripts;
pub mod ssh;
pub mod terminfo;

pub use config::ShellIntegrationConfig;
pub use detect::{detect, NativeMarks, ShellInfo, ShellKind, Version};
pub use inject::Injection;
pub use plan::{prepare, prepare_with, SpawnPlan};
pub use ssh::{persistent_session_command, terminfo_install_command};
pub use terminfo::{install_local as install_terminfo, InstallOutcome};
