//! `termira terminfo install`: install the `termira` terminfo description locally.

use std::process::ExitCode;

use termira_args::{Error, ErrorKind, Matches};
use termira_shell::InstallOutcome;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminfoCmd {
    /// Compile and install the description into `~/.terminfo` (`tic -x`).
    Install,
}

impl TerminfoCmd {
    pub(crate) fn from_matches(m: &Matches) -> Result<Self, Error> {
        match m.subcommand() {
            Some(("install", _)) => Ok(TerminfoCmd::Install),
            _ => Err(Error::new(ErrorKind::SubcommandRequired, "error: `terminfo` needs a subcommand\n".into())),
        }
    }
}

/// Run the command; exit code 1 if installation fails (for example when `tic` is missing).
pub fn run(cmd: &TerminfoCmd) -> ExitCode {
    match cmd {
        TerminfoCmd::Install => match termira_shell::install_terminfo() {
            Ok(InstallOutcome::Installed(dir)) => {
                println!("terminfo termira installed in {}", dir.display());
                ExitCode::SUCCESS
            }
            Ok(InstallOutcome::AlreadyInstalled) => {
                println!("terminfo termira is already installed");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("termira: terminfo install: {e}");
                ExitCode::from(1)
            }
        },
    }
}
