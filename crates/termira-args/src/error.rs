//! Parse errors, with the text already formatted.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    UnknownArgument,
    UnknownSubcommand,
    InvalidValue,
    MissingValue,
    MissingRequired,
    Conflict,
    SubcommandRequired,
    /// `-h` / `--help`: normal exit on stdout.
    DisplayHelp,
    /// Help shown because arguments were missing: stderr, exit code 2.
    DisplayHelpOnMissing,
    DisplayVersion,
}

#[derive(Clone, Debug)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: String) -> Self {
        Error { kind, message }
    }

    /// Usage error: `error: {msg}` followed by the usage reminder and the help line.
    pub fn usage(kind: ErrorKind, msg: &str, tip: Option<String>, usage: &str) -> Self {
        let mut m = format!("error: {msg}\n");
        if let Some(t) = tip {
            m.push_str(&format!("\n  tip: {t}\n"));
        }
        m.push_str(&format!("\nUsage: {usage}\n\nFor more information, try '--help'.\n"));
        Error { kind, message: m }
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Full text, ready to display.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// True when the text goes to stderr (everything except requested help and version).
    pub fn use_stderr(&self) -> bool {
        !matches!(self.kind, ErrorKind::DisplayHelp | ErrorKind::DisplayVersion)
    }

    pub fn exit_code(&self) -> i32 {
        if self.use_stderr() {
            2
        } else {
            0
        }
    }

    /// Print the error (or the help) and exit the process.
    pub fn exit(&self) -> ! {
        use std::io::Write;
        if self.use_stderr() {
            let _ = write!(std::io::stderr(), "{self}");
        } else {
            let _ = write!(std::io::stdout(), "{self}");
        }
        std::process::exit(self.exit_code())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}
