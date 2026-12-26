//! `termira msg`: arguments, commands, and translation into a control-protocol request.

use std::path::PathBuf;

use termira_args::{Error, ErrorKind, Matches};
use termira_ipc::{Request, SpawnOpts, Target};

use crate::build::{required, string, text};
use crate::enums::{BroadcastArg, DirArg, SplitArg};
use crate::text::unescape;

#[derive(Debug, Clone)]
pub struct MsgArgs {
    /// Control socket (default: $XDG_RUNTIME_DIR/termira.sock).
    pub socket: Option<PathBuf>,
    /// Seconds to wait for the instance to answer.
    pub timeout: u64,
    pub command: MsgCommand,
}

/// Select the pane a command applies to (default: the focused pane).
#[derive(Debug, Clone, Default)]
pub struct TargetArgs {
    /// Pane id (see `msg list`; inside a pane, $TERMIRA_PANE is the default).
    pub pane: Option<u64>,
    /// Pane whose title matches exactly.
    pub pane_title: Option<String>,
    /// Every pane of this broadcast group.
    pub in_group: Option<String>,
    /// Every pane of every tab.
    pub all: bool,
}

impl TargetArgs {
    pub fn target(&self) -> Target {
        if self.all {
            Target::All
        } else if let Some(g) = &self.in_group {
            Target::Group(g.clone())
        } else if let Some(t) = &self.pane_title {
            Target::Title(t.clone())
        } else if let Some(i) = self.pane {
            Target::Id(i)
        } else if let Some(i) = std::env::var("TERMIRA_PANE").ok().and_then(|v| v.parse().ok()) {
            Target::Id(i)
        } else {
            Target::Focused
        }
    }

    pub(crate) fn from_matches(m: &Matches) -> Result<Self, Error> {
        Ok(TargetArgs {
            pane: m.parsed("pane")?,
            pane_title: string(m, "pane_title"),
            in_group: string(m, "in_group"),
            all: m.flag("all"),
        })
    }
}

/// Options for a newly created terminal.
#[derive(Debug, Clone, Default)]
pub struct SpawnArgs {
    /// Profile for the new terminal.
    pub profile: Option<String>,
    /// Working directory.
    pub cwd: Option<String>,
    /// Command to run (through `sh -c`).
    pub command: Option<String>,
    /// Title of the pane.
    pub title: Option<String>,
    /// Broadcast group of the pane.
    pub group: Option<String>,
}

impl SpawnArgs {
    pub fn opts(&self) -> SpawnOpts {
        SpawnOpts {
            profile: self.profile.clone(),
            cwd: self.cwd.clone(),
            command: self.command.clone(),
            title: self.title.clone(),
            group: self.group.clone(),
        }
    }

    pub(crate) fn from_matches(m: &Matches) -> Self {
        SpawnArgs {
            profile: string(m, "profile"),
            cwd: string(m, "cwd"),
            command: string(m, "command"),
            title: string(m, "title"),
            group: string(m, "group"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum MsgCommand {
    /// Check that an instance is running and print its version.
    Ping,
    /// List the panes (id, tab, title, directory, group, size).
    List {
        /// Output JSON instead of a table.
        json: bool,
    },
    /// Open a new tab.
    NewTab(SpawnArgs),
    /// Open a new window in this process.
    NewWindow(SpawnArgs),
    /// Split a pane. `horizontal` stacks panes top/bottom, `vertical` puts them side by side.
    Split { orientation: SplitArg, target: TargetArgs, spawn: SpawnArgs },
    /// Focus a pane.
    Focus(TargetArgs),
    /// Move the focus to the neighbouring pane in a direction.
    FocusDirection { direction: DirArg },
    /// Type text into one or several panes. `\n`, `\t`, `\e` and `\\` escapes are interpreted.
    SendText { text: String, enter: bool, target: TargetArgs },
    /// Print the visible text of a pane (or its scrollback).
    GetText { target: TargetArgs, scrollback: bool, lines: Option<usize> },
    /// Set the title of a pane.
    SetTitle { title: String, target: TargetArgs },
    /// Put a pane into a broadcast group (omit GROUP to remove it from its group).
    SetGroup { group: Option<String>, target: TargetArgs },
    /// Close a pane.
    Close(TargetArgs),
    /// Close the current tab.
    CloseTab,
    /// Toggle zoom of a pane.
    Zoom(TargetArgs),
    /// Open a named layout from the configuration in new tab(s).
    Layout { name: String },
    /// Open a saved connection (connections.toml) in a new tab.
    Connect { id: String, sftp: bool },
    /// Attach a tmux session in control mode.
    TmuxAttach { session: Option<String> },
    /// Run a plugin from [[plugins]] by name.
    Plugin { name: String },
    /// Attach a script plugin (.rhai) to panes, or detach it.
    ScriptAttach { name: String, detach: bool, target: TargetArgs },
    /// Run a file of msg commands, one per line.
    Script { file: PathBuf },
    /// Choose where typed input is broadcast.
    Broadcast { mode: BroadcastArg },
    /// Make a pane read-only (ignore keyboard input) or writable again (`on` or `off`).
    Readonly { state: String, target: TargetArgs },
    /// Send one key to the open global search overlay.
    OverlayKey { key: String },
    /// Set the title of the active tab (omit TITLE for automatic titles).
    SetTabTitle { title: Option<String> },
    /// Set the window title (omit TITLE for automatic titles).
    SetWindowTitle { title: Option<String> },
    /// Set the text of the status bar (`clear`: back to the templates).
    SetStatus { left: Option<String>, right: Option<String>, clear: bool },
    /// Move a pane into a tab of its own.
    MovePaneToNewTab(TargetArgs),
    /// Move the divider next to a pane.
    AdjustPaneSize { direction: DirArg, amount: u16, target: TargetArgs },
    /// Mark the tab of a pane: it gets a dot while in the background.
    Notice { target: TargetArgs, text: Option<String>, state: Option<String>, title: Option<String> },
    /// Run any bindable action by name.
    Action { name: String },
    /// Reload the configuration file.
    ReloadConfig,
    /// Save the session now.
    SaveSession,
    /// Quit the running instance.
    Quit,
}

impl MsgArgs {
    pub(crate) fn from_matches(m: &Matches) -> Result<Self, Error> {
        let (name, sub) = m
            .subcommand()
            .ok_or_else(|| Error::new(ErrorKind::SubcommandRequired, "error: a subcommand is required\n".into()))?;
        Ok(MsgArgs { socket: None, timeout: m.parsed("timeout")?.unwrap_or(5), command: MsgCommand::from_matches(name, sub)? })
    }
}

impl MsgCommand {
    fn from_matches(name: &str, m: &Matches) -> Result<Self, Error> {
        let target = || TargetArgs::from_matches(m);
        let spawn = || SpawnArgs::from_matches(m);
        Ok(match name {
            "ping" => MsgCommand::Ping,
            "list" => MsgCommand::List { json: m.flag("json") },
            "new-tab" => MsgCommand::NewTab(spawn()),
            "new-window" => MsgCommand::NewWindow(spawn()),
            "split" => MsgCommand::Split { orientation: required(m, "orientation")?, target: target()?, spawn: spawn() },
            "focus" => MsgCommand::Focus(target()?),
            "focus-direction" => MsgCommand::FocusDirection { direction: required(m, "direction")? },
            "send-text" => MsgCommand::SendText { text: text(m, "text")?, enter: m.flag("enter"), target: target()? },
            "get-text" => MsgCommand::GetText { target: target()?, scrollback: m.flag("scrollback"), lines: m.parsed("lines")? },
            "set-title" => MsgCommand::SetTitle { title: text(m, "title")?, target: target()? },
            "set-group" => MsgCommand::SetGroup { group: string(m, "group"), target: target()? },
            "close" => MsgCommand::Close(target()?),
            "close-tab" => MsgCommand::CloseTab,
            "zoom" => MsgCommand::Zoom(target()?),
            "layout" => MsgCommand::Layout { name: text(m, "name")? },
            "plugin" => MsgCommand::Plugin { name: text(m, "name")? },
            "script-attach" => MsgCommand::ScriptAttach { name: text(m, "name")?, detach: m.flag("detach"), target: target()? },
            "script" => MsgCommand::Script { file: PathBuf::from(text(m, "file")?) },
            "tmux-attach" => MsgCommand::TmuxAttach { session: string(m, "session") },
            "connect" => MsgCommand::Connect { id: text(m, "id")?, sftp: m.flag("sftp") },
            "broadcast" => MsgCommand::Broadcast { mode: required(m, "mode")? },
            "readonly" => MsgCommand::Readonly { state: text(m, "state")?, target: target()? },
            "overlay-key" => MsgCommand::OverlayKey { key: text(m, "key")? },
            "set-tab-title" => MsgCommand::SetTabTitle { title: string(m, "title") },
            "set-window-title" => MsgCommand::SetWindowTitle { title: string(m, "title") },
            "set-status" => {
                let (left, right, clear) = (string(m, "left"), string(m, "right"), m.flag("clear"));
                if !clear && left.is_none() && right.is_none() {
                    return Err(Error::new(ErrorKind::MissingRequired, "error: set-status needs --left, --right or --clear\n".to_string()));
                }
                MsgCommand::SetStatus { left, right, clear }
            }
            "move-pane-to-new-tab" => MsgCommand::MovePaneToNewTab(target()?),
            "adjust-pane-size" => MsgCommand::AdjustPaneSize {
                direction: required(m, "direction")?,
                amount: m.parsed("amount")?.unwrap_or(1),
                target: target()?,
            },
            "notice" => MsgCommand::Notice { target: target()?, text: string(m, "text"), state: string(m, "state"), title: string(m, "title") },
            "action" => MsgCommand::Action { name: text(m, "name")? },
            "reload-config" => MsgCommand::ReloadConfig,
            "save-session" => MsgCommand::SaveSession,
            "quit" => MsgCommand::Quit,
            other => return Err(Error::new(ErrorKind::UnknownSubcommand, format!("error: unrecognized subcommand '{other}'\n"))),
        })
    }

    /// Translate into the wire request.
    pub fn to_request(&self) -> Request {
        match self {
            MsgCommand::Ping => Request::Ping,
            MsgCommand::List { .. } => Request::List,
            MsgCommand::NewTab(s) => Request::NewTab { opts: s.opts() },
            MsgCommand::NewWindow(s) => Request::NewWindow { opts: s.opts() },
            MsgCommand::Split { orientation, target, spawn } => {
                Request::Split { target: target.target(), orientation: (*orientation).into(), opts: spawn.opts() }
            }
            MsgCommand::Focus(t) => Request::Focus { target: t.target() },
            MsgCommand::FocusDirection { direction } => Request::FocusDirection { direction: (*direction).into() },
            MsgCommand::SendText { text, enter, target } => {
                let mut t = unescape(text);
                if *enter {
                    t.push('\r');
                } else {
                    t = t.replace('\n', "\r");
                }
                Request::SendText { target: target.target(), text: t }
            }
            MsgCommand::GetText { target, scrollback, lines } => {
                Request::GetText { target: target.target(), scrollback: *scrollback, lines: *lines }
            }
            MsgCommand::SetTitle { title, target } => Request::SetTitle { target: target.target(), title: title.clone() },
            MsgCommand::SetGroup { group, target } => Request::SetGroup { target: target.target(), group: group.clone() },
            MsgCommand::Close(t) => Request::Close { target: t.target() },
            MsgCommand::CloseTab => Request::CloseTab,
            MsgCommand::Zoom(t) => Request::Zoom { target: t.target() },
            MsgCommand::Layout { name } => Request::Layout { name: name.clone() },
            MsgCommand::Plugin { name } => Request::Plugin { name: name.clone() },
            MsgCommand::ScriptAttach { name, detach, target } => Request::ScriptAttach { target: target.target(), name: name.clone(), detach: *detach },
            // A script is not a request: `termira` runs it line by line (see `msg::run_script`).
            MsgCommand::Script { .. } => Request::Ping,
            MsgCommand::TmuxAttach { session } => Request::TmuxAttach { session: session.clone() },
            MsgCommand::Connect { id, sftp } => Request::Connect { id: id.clone(), sftp: *sftp },
            MsgCommand::Broadcast { mode } => Request::Broadcast { mode: (*mode).into() },
            MsgCommand::Readonly { state, target } => Request::Readonly { target: target.target(), on: state == "on" },
            MsgCommand::Action { name } => Request::Action { name: name.clone() },
            MsgCommand::OverlayKey { key } => Request::OverlayKey { key: key.clone() },
            MsgCommand::SetTabTitle { title } => Request::SetTabTitle { title: title.clone().unwrap_or_default() },
            MsgCommand::SetWindowTitle { title } => Request::SetWindowTitle { title: title.clone().unwrap_or_default() },
            MsgCommand::SetStatus { left, right, clear } => Request::SetStatus { left: left.clone(), right: right.clone(), clear: *clear },
            MsgCommand::MovePaneToNewTab(t) => Request::MovePaneToNewTab { target: t.target() },
            MsgCommand::AdjustPaneSize { direction, amount, target } => {
                Request::AdjustPaneSize { target: target.target(), direction: (*direction).into(), cells: *amount }
            }
            MsgCommand::Notice { target, text, state, title } => Request::Notice { target: target.target(), text: text.clone(), state: state.clone(), title: title.clone() },
            MsgCommand::ReloadConfig => Request::ReloadConfig,
            MsgCommand::SaveSession => Request::SaveSession,
            MsgCommand::Quit => Request::Quit,
        }
    }
}
