//! Abstraction of the driven terminal. The MCP server knows only this trait; [`crate::client::Client`] implements it
//! on top of the `termira-ipc` IPC protocol, and the tests use a fake terminal.

use std::fmt;

pub use termira_ipc::PaneInfo;
pub use termira_layout::Orientation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError(pub String);

impl BackendError {
    pub fn new(m: impl Into<String>) -> BackendError {
        BackendError(m.into())
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BackendError {}

impl From<std::io::Error> for BackendError {
    fn from(e: std::io::Error) -> Self {
        BackendError(format!("input/output error: {e}"))
    }
}

pub type BackendResult<T> = Result<T, BackendError>;

#[derive(Debug, Clone, PartialEq)]
pub enum OpenKind {
    Tab,
    Split { target: u64, orientation: Orientation },
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenSpec {
    pub kind: OpenKind,
    pub cwd: Option<String>,
    pub command: Option<String>,
    pub title: Option<String>,
}

pub trait Backend {
    /// Terminal version (reply to `ping`).
    fn version(&mut self) -> BackendResult<String>;
    fn list_panes(&mut self) -> BackendResult<Vec<PaneInfo>>;
    /// Text of a pane: the visible screen, or the full history (`scrollback`) limited to the last `lines` lines.
    fn read_text(&mut self, pane: u64, scrollback: bool, lines: Option<usize>) -> BackendResult<String>;
    /// Output of the last finished command block.
    fn last_output(&mut self, pane: u64) -> BackendResult<String>;
    /// Writes as-is into the pane (equivalent to keystrokes).
    fn send_text(&mut self, pane: u64, text: &str) -> BackendResult<()>;
    /// Opens a tab or a pane; returns the created identifier.
    fn open(&mut self, spec: &OpenSpec) -> BackendResult<u64>;
}
