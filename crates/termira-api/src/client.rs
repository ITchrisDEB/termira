//! Library client for the current `termira-ipc` IPC protocol (JSON per line over a Unix socket).
//! Each call opens a connection (the protocol is "one request, one reply").

use std::path::{Path, PathBuf};
use std::time::Duration;

use termira_ipc::{Request, Response, SpawnOpts, Target};

use crate::backend::{Backend, BackendError, BackendResult, OpenKind, OpenSpec, PaneInfo};

#[derive(Debug, Clone)]
pub struct Client {
    socket: PathBuf,
    timeout: Duration,
    prompt_marker: Option<String>,
}

impl Client {
    pub fn new(socket: impl AsRef<Path>) -> Client {
        Client { socket: socket.as_ref().to_path_buf(), timeout: Duration::from_secs(5), prompt_marker: None }
    }

    pub fn with_timeout(mut self, t: Duration) -> Client {
        self.timeout = t;
        self
    }

    /// Shell prompt prefix (e.g. `"$ "`, `"❯ "`). The current IPC protocol has no "last block" request
    /// (the terminal knows it via OSC 133 but does not expose it): without a marker, `last_output` fails clearly;
    /// with a marker, the output is inferred from the text between the last two prompt lines.
    pub fn with_prompt_marker(mut self, marker: impl Into<String>) -> Client {
        self.prompt_marker = Some(marker.into());
        self
    }

    /// Raw request, converting `Response::Error` into an error.
    pub fn call(&self, req: &Request) -> BackendResult<Response> {
        match termira_ipc::request(&self.socket, req, self.timeout)? {
            Response::Error { message } => Err(BackendError(message)),
            r => Ok(r),
        }
    }

    fn expect_ok(&self, req: &Request) -> BackendResult<()> {
        match self.call(req)? {
            Response::Ok | Response::Created { .. } => Ok(()),
            other => Err(BackendError(format!("unexpected reply: {other:?}"))),
        }
    }
}

/// Text between the last two lines starting with `marker` (the last one is the current prompt).
/// `None` if fewer than two prompts are visible.
pub fn extract_last_block(text: &str, marker: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let prompts: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.starts_with(marker)).map(|(i, _)| i).collect();
    let [.., prev, last] = prompts[..] else { return None };
    Some(lines[prev + 1..last].join("\n"))
}

fn spawn_opts(spec: &OpenSpec) -> SpawnOpts {
    SpawnOpts { cwd: spec.cwd.clone(), command: spec.command.clone(), title: spec.title.clone(), ..Default::default() }
}

impl Backend for Client {
    fn version(&mut self) -> BackendResult<String> {
        match self.call(&Request::Ping)? {
            Response::Pong { version } => Ok(version),
            other => Err(BackendError(format!("unexpected reply to ping: {other:?}"))),
        }
    }

    fn list_panes(&mut self) -> BackendResult<Vec<PaneInfo>> {
        match self.call(&Request::List)? {
            Response::Panes { panes } => Ok(panes),
            other => Err(BackendError(format!("unexpected reply to list: {other:?}"))),
        }
    }

    fn read_text(&mut self, pane: u64, scrollback: bool, lines: Option<usize>) -> BackendResult<String> {
        match self.call(&Request::GetText { target: Target::Id(pane), scrollback, lines })? {
            Response::Text { text } => Ok(text),
            other => Err(BackendError(format!("unexpected reply to get-text: {other:?}"))),
        }
    }

    fn last_output(&mut self, pane: u64) -> BackendResult<String> {
        let Some(marker) = self.prompt_marker.clone() else {
            return Err(BackendError::new(
                "the current IPC protocol does not expose the last command block; configure a prompt marker (prompt_marker)",
            ));
        };
        let text = self.read_text(pane, true, None)?;
        extract_last_block(&text, &marker)
            .ok_or_else(|| BackendError::new("fewer than two visible prompts: cannot delimit the last block"))
    }

    fn send_text(&mut self, pane: u64, text: &str) -> BackendResult<()> {
        self.expect_ok(&Request::SendText { target: Target::Id(pane), text: text.to_string() })
    }

    fn open(&mut self, spec: &OpenSpec) -> BackendResult<u64> {
        let opts = spawn_opts(spec);
        let req = match &spec.kind {
            OpenKind::Tab => Request::NewTab { opts },
            OpenKind::Split { target, orientation } => {
                Request::Split { target: Target::Id(*target), orientation: *orientation, opts }
            }
        };
        match self.call(&req)? {
            Response::Created { id } => Ok(id),
            other => Err(BackendError(format!("unexpected reply to open: {other:?}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_block_between_two_prompts() {
        let t = "$ ls\na\nb\n$ pwd\n/home\n$ ";
        assert_eq!(extract_last_block(t, "$ ").as_deref(), Some("/home"));
        assert_eq!(extract_last_block("$ ls\nx", "$ "), None);
        assert_eq!(extract_last_block("$ a\n$ ", "$ ").as_deref(), Some(""));
    }
}
