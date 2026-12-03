//! Pseudo-terminal creation and child spawning.
//!
//! `openpty` (`pty_unix.rs`).

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct SpawnConfig {
    /// Program and arguments. Must not be empty.
    pub argv: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(OsString, OsString)>,
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

#[cfg(unix)]
mod pty_unix;
#[cfg(unix)]
pub use pty_unix::*;
