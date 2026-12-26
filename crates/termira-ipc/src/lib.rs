//! Remote control protocol: one JSON object per line over a Unix socket.
//! Replaces Terminator's D-Bus `remotinator` and works the same on Wayland and X11.

use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use termira_layout::{Direction, Orientation};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SpawnOpts {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
}

/// Which pane a request targets.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(tag = "by", content = "value", rename_all = "lowercase")]
pub enum Target {
    /// The focused pane (default).
    #[default]
    Focused,
    Id(u64),
    Title(String),
    Group(String),
    All,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum Request {
    Ping,
    List,
    NewTab { #[serde(default)] opts: SpawnOpts },
    NewWindow { #[serde(default)] opts: SpawnOpts },
    Split { #[serde(default)] target: Target, orientation: Orientation, #[serde(default)] opts: SpawnOpts },
    Focus { target: Target },
    FocusDirection { direction: Direction },
    SendText { #[serde(default)] target: Target, text: String },
    GetText { #[serde(default)] target: Target, #[serde(default)] scrollback: bool, #[serde(default)] lines: Option<usize> },
    SetTitle { #[serde(default)] target: Target, title: String },
    SetGroup { #[serde(default)] target: Target, group: Option<String> },
    Close { #[serde(default)] target: Target },
    CloseTab,
    Zoom { #[serde(default)] target: Target },
    Layout { name: String },
    /// Opens a saved connection (`connections.toml`) in a new tab; `sftp` starts the system sftp client.
    Connect { id: String, #[serde(default)] sftp: bool },
    /// Attaches a tmux session in control mode (each tmux window becomes a tab).
    /// Runs a `[[plugins]]` plugin by name, with the active pane's context.
    Plugin { name: String },
    /// Attaches a script plugin (`.rhai`) to panes, or detaches it: an attached plugin gets the events of its panes only.
    ScriptAttach { #[serde(default)] target: Target, name: String, #[serde(default)] detach: bool },
    TmuxAttach { #[serde(default)] session: Option<String> },
    Broadcast { mode: BroadcastMode },
    Readonly { #[serde(default)] target: Target, on: bool },
    Action { name: String },
    /// Sends one key to the open global search overlay (`text:abc`, `enter`, `escape`, `down`, `up`, `pagedown`, `pageup`, `backspace`, `alt+c`, `alt+r`); replies with its state.
    OverlayKey { key: String },
    /// Set the title of the active tab (empty = automatic).
    SetTabTitle { title: String },
    /// Set the window title (empty = automatic).
    SetWindowTitle { title: String },
    /// Set the text of the status bar per side (`None` = unchanged); `clear` first goes back to the templates.
    SetStatus { #[serde(default)] left: Option<String>, #[serde(default)] right: Option<String>, #[serde(default)] clear: bool },
    /// Move a pane into a tab of its own.
    MovePaneToNewTab { #[serde(default)] target: Target },
    /// Move the divider next to a pane by `cells` cells in a direction.
    AdjustPaneSize { #[serde(default)] target: Target, direction: Direction, cells: u16 },
    /// Mark the tab of a pane as having something to look at (blue dot while in the background).
    /// Without `text`, `state` and `title`: only the dot. With them (and `[agents] enabled = true`):
    /// the agent tracking records the notice and may show a bubble / desktop notification.
    Notice { #[serde(default)] target: Target, #[serde(default)] text: Option<String>, #[serde(default)] state: Option<String>, #[serde(default)] title: Option<String> },
    ReloadConfig,
    SaveSession,
    Quit,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BroadcastMode {
    All,
    Tab,
    Group,
    Off,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PaneInfo {
    pub id: u64,
    pub tab: usize,
    pub title: String,
    pub cwd: Option<String>,
    pub group: Option<String>,
    pub focused: bool,
    pub size: (u16, u16),
    pub running: bool,
    /// Profile requested for this pane.
    #[serde(default)]
    pub profile: String,
    /// `[[auto_profile]]` rules that currently apply (highest priority first).
    #[serde(default)]
    pub rules: Vec<String>,
    /// Agent tracked in this pane, `type:state` (for example `claude:blocked`), with `[agents] enabled = true`.
    #[serde(default)]
    pub agent: Option<String>,
    /// Label of the pane's tab as shown (manual title, else `window.tab_title_template`, else the focused pane's title).
    #[serde(default)]
    pub tab_title: String,
    /// Text of the status bar (left, right), on the focused pane only, when the bar is shown.
    #[serde(default)]
    pub status: Option<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Response {
    Ok,
    Error { message: String },
    Pong { version: String },
    Panes { panes: Vec<PaneInfo> },
    Text { text: String },
    Created { id: u64 },
}

impl Response {
    pub fn err(m: impl Into<String>) -> Response {
        Response::Error { message: m.into() }
    }
}

pub fn encode<T: Serialize>(v: &T) -> String {
    let mut s = serde_json::to_string(v).expect("serialisable");
    s.push('\n');
    s
}

/// Send one request and wait for the single reply line.
#[cfg(unix)]
pub fn request(socket: &Path, req: &Request, timeout: Duration) -> std::io::Result<Response> {
    let mut s = UnixStream::connect(socket)?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout))?;
    s.write_all(encode(req).as_bytes())?;
    s.flush()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line)?;
    parse_reply(&line)
}

fn parse_reply(line: &str) -> std::io::Result<Response> {
    serde_json::from_str(line.trim())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad reply: {e}")))
}

pub fn decode_request(line: &str) -> Result<Request, String> {
    serde_json::from_str(line.trim()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_roundtrip() {
        let r = Request::Split {
            target: Target::Id(3),
            orientation: Orientation::Vertical,
            opts: SpawnOpts { command: Some("htop".into()), ..Default::default() },
        };
        let line = encode(&r);
        assert!(line.ends_with('\n'));
        assert_eq!(decode_request(&line).unwrap(), r);
    }

    #[test]
    fn defaults_apply() {
        let r = decode_request(r#"{"cmd":"send-text","text":"ls\n"}"#).unwrap();
        assert_eq!(r, Request::SendText { target: Target::Focused, text: "ls\n".into() });
        assert!(decode_request(r#"{"cmd":"nope"}"#).is_err());
    }

    #[test]
    fn set_status_and_new_pane_fields() {
        let r = decode_request(r#"{"cmd":"set-status","left":"x"}"#).unwrap();
        assert_eq!(r, Request::SetStatus { left: Some("x".into()), right: None, clear: false });
        let r = Request::SetStatus { left: None, right: Some("y".into()), clear: true };
        assert_eq!(decode_request(&encode(&r)).unwrap(), r);
        // A 1.6.3 answer (without tab_title and status) is still read.
        let old = r#"{"status":"panes","panes":[{"id":1,"tab":0,"title":"t","cwd":null,"group":null,"focused":true,"size":[80,24],"running":true}]}"#;
        match serde_json::from_str::<Response>(old).unwrap() {
            Response::Panes { panes } => assert_eq!((panes[0].tab_title.as_str(), panes[0].status.clone()), ("", None)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn response_roundtrip() {
        let r = Response::Created { id: 7 };
        let s = encode(&r);
        assert_eq!(serde_json::from_str::<Response>(s.trim()).unwrap(), r);
    }
}
