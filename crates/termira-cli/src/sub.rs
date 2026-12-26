//! Top-level subcommands and their arguments.

use std::path::PathBuf;

use termira_args::{Error, ErrorKind, Matches, Shell};

use crate::build::{path, required, string, strings, text};
use crate::config_cmd::ConfigArgs;
use crate::enums::ShellArg;
use crate::msg::MsgArgs;
use crate::terminfo_cmd::TerminfoCmd;

#[derive(Debug, Clone)]
pub enum Sub {
    /// Control a running termira instance (list panes, split, send text, read output...).
    Msg(MsgArgs),
    /// Print a shell completion script.
    Completions { shell: Shell },
    /// Persistent terminals: shells that keep running when the window closes or SSH drops.
    Keeper { cmd: KeeperCmd },
    /// Multiplexer daemon: sessions that outlive the window, local or over SSH.
    Mux { cmd: MuxCmd },
    /// Script plugins of the in-process runtime: list the installed ones, check a file.
    Plugin { cmd: PluginCmd },
    /// Print the shell snippet that enables prompt navigation (OSC 133), `copy-last-output` and
    /// directory tracking (OSC 7).
    ShellIntegration { shell: ShellArg },
    /// Generate the man pages (termira.1, termira-msg.1, termira.toml.5, ...).
    Man {
        /// Write the pages into DIR instead of printing termira(1) on stdout.
        dir: Option<PathBuf>,
    },
    /// Inspect and edit the configuration file (validate, show, diff, get, set, list-*).
    Config(ConfigArgs),
    /// Install the terminfo description `termira` locally.
    Terminfo(TerminfoCmd),
    /// List the GPUs, the graphics API of each and whether the window can be translucent with it.
    Gpu,
}

#[derive(Debug, Clone)]
pub enum PluginCmd {
    /// List the plugins of the plugin directory with their handlers.
    List,
    /// Compile a plugin file and run its top level under the sandbox limits, without installing it.
    Check { file: PathBuf },
    /// Run one handler of a plugin file and print the effects it asks for.
    Run { file: PathBuf, event: String, args: Vec<String>, cwd: Option<String>, title: Option<String>, profile: Option<String> },
    /// Print the plugin API as Markdown.
    Api,
}

#[derive(Debug, Clone)]
pub enum MuxCmd {
    /// `listen_tls`: also accept TLS clients on this address; `allow_clients`: fingerprints of client certificates that are the owner.
    Daemon { listen_tls: Option<String>, allow_clients: Vec<String> },
    /// `guest`: never supplies the owner's token (for SSH keys given to guests).
    Proxy { guest: bool },
    /// `tls`: reach a remote daemon over TLS instead of the local socket.
    List { tls: Option<TlsOpts> },
    /// Create (if missing) and print the fingerprint of this machine's TLS identity (`client`: the client certificate, else the daemon's).
    TlsId { client: bool },
    /// Replace the TLS identity (`client`: this machine's client certificate); `revoke_old` lists the old fingerprint as revoked.
    TlsRotate { client: bool, revoke_old: bool },
    /// Revoke a client certificate fingerprint, or list the revoked ones (`fingerprint` empty).
    TlsRevoke { fingerprint: Option<String>, reason: String },
    /// Invite a guest to a session and ask the host about every join request.
    Share { session: String, writable: bool, ttl_secs: u32, label: String },
    /// Invites and guests of the local daemon.
    Peers,
    Revoke { id: u64 },
    /// Join a shared session as a guest (`ssh` = remote host running the daemon).
    Join { token: String, ssh: Option<String>, tls: Option<TlsOpts> },
}

/// How to reach a daemon over TLS.
#[derive(Debug, Clone)]
pub struct TlsOpts {
    pub addr: String,
    /// Expected server fingerprint; without it the known-hosts file decides.
    pub pin: Option<String>,
    /// Record the fingerprint of a server seen for the first time (trust on first use).
    pub accept_new: bool,
    /// Present this machine's client certificate (makes the client the owner when the daemon lists it).
    pub client_cert: bool,
}

fn tls_opts(sm: &Matches) -> Option<TlsOpts> {
    string(sm, "tls").map(|addr| TlsOpts { addr, pin: string(sm, "pin"), accept_new: sm.flag("accept-new"), client_cert: sm.flag("client-cert") })
}

#[derive(Debug, Clone)]
pub enum KeeperCmd {
    /// List the persistent sessions of this user.
    List,
    /// Attach the current terminal to a persistent session (Ctrl+] detaches).
    Attach {
        /// Session name (letters, digits, `.`, `_`, `-`).
        name: String,
        /// Create the session first (running COMMAND or the login shell) when it does not exist.
        create: bool,
        /// Working directory for a newly created session.
        cwd: Option<PathBuf>,
        /// Program and arguments for a newly created session.
        command: Vec<String>,
    },
    /// Terminate a persistent session and what runs in it.
    Kill {
        /// Session name.
        name: String,
    },
    /// Internal: run the daemon of a session (started by termira itself).
    Run { name: String, size: String, cwd: Option<PathBuf>, command: Vec<String> },
}

impl KeeperCmd {
    fn from_matches(name: &str, m: &Matches) -> Result<Self, Error> {
        Ok(match name {
            "list" => KeeperCmd::List,
            "attach" => KeeperCmd::Attach {
                name: text(m, "name")?,
                create: m.flag("create"),
                cwd: path(m, "cwd"),
                command: strings(m, "command"),
            },
            "kill" => KeeperCmd::Kill { name: text(m, "name")? },
            "run" => KeeperCmd::Run {
                name: text(m, "name")?,
                size: m.get("size").unwrap_or("80x24x8x16").to_string(),
                cwd: path(m, "cwd"),
                command: strings(m, "command"),
            },
            other => return Err(Error::new(ErrorKind::UnknownSubcommand, format!("error: unrecognized subcommand '{other}'\n"))),
        })
    }
}

impl Sub {
    pub(crate) fn from_matches(name: &str, m: &Matches) -> Result<Self, Error> {
        let inner = |what: &str| {
            m.subcommand().ok_or_else(|| Error::new(ErrorKind::SubcommandRequired, format!("error: `{what}` needs a subcommand\n")))
        };
        Ok(match name {
            "msg" => Sub::Msg(MsgArgs::from_matches(m)?),
            "completions" => Sub::Completions { shell: required(m, "shell")? },
            "keeper" => {
                let (n, sm) = inner("keeper")?;
                Sub::Keeper { cmd: KeeperCmd::from_matches(n, sm)? }
            }
            "mux" => {
                let (n, sm) = inner("mux")?;
                let num = |id: &str, default: u64| -> Result<u64, Error> {
                    match string(sm, id) {
                        None => Ok(default),
                        Some(v) => v.parse().map_err(|_| Error::new(ErrorKind::InvalidValue, format!("error: invalid value '{v}' for '{id}'\n"))),
                    }
                };
                Sub::Mux {
                    cmd: match n {
                        "daemon" => MuxCmd::Daemon { listen_tls: string(sm, "listen-tls"), allow_clients: string(sm, "allow-client").map(|v| v.split(',').map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect()).unwrap_or_default() },
                        "proxy" => MuxCmd::Proxy { guest: sm.flag("guest") },
                        "list" => MuxCmd::List { tls: tls_opts(sm) },
                        "tls-id" => MuxCmd::TlsId { client: sm.flag("client") },
                        "tls-rotate" => MuxCmd::TlsRotate { client: sm.flag("client"), revoke_old: sm.flag("revoke-old") },
                        "tls-revoke" => MuxCmd::TlsRevoke { fingerprint: string(sm, "fingerprint"), reason: string(sm, "reason").unwrap_or_default() },
                        "share" => MuxCmd::Share { session: text(sm, "session")?, writable: sm.flag("rw"), ttl_secs: num("ttl", 900)?.min(u32::MAX as u64) as u32, label: string(sm, "label").unwrap_or_default() },
                        "peers" => MuxCmd::Peers,
                        "revoke" => MuxCmd::Revoke { id: num("id", 0)? },
                        "join" => MuxCmd::Join { token: text(sm, "token")?, ssh: string(sm, "ssh"), tls: tls_opts(sm) },
                        other => return Err(Error::new(ErrorKind::UnknownSubcommand, format!("error: unrecognized subcommand '{other}'\n"))),
                    },
                }
            }
            "plugin" => {
                let (n, sm) = inner("plugin")?;
                Sub::Plugin {
                    cmd: match n {
                        "list" => PluginCmd::List,
                        "check" => PluginCmd::Check { file: path(sm, "file").ok_or_else(|| Error::new(ErrorKind::MissingRequired, "error: `plugin check` needs FILE\n".into()))? },
                        "run" => PluginCmd::Run {
                            file: path(sm, "file").ok_or_else(|| Error::new(ErrorKind::MissingRequired, "error: `plugin run` needs FILE\n".into()))?,
                            event: text(sm, "event")?,
                            args: ["arg1", "arg2", "arg3"].iter().filter_map(|a| string(sm, a)).collect(),
                            cwd: string(sm, "cwd"),
                            title: string(sm, "title"),
                            profile: string(sm, "profile"),
                        },
                        "api" => PluginCmd::Api,
                        other => return Err(Error::new(ErrorKind::UnknownSubcommand, format!("error: unrecognized subcommand '{other}'\n"))),
                    },
                }
            }
            "shell-integration" => Sub::ShellIntegration { shell: required(m, "shell")? },
            "man" => Sub::Man { dir: path(m, "dir") },
            "config" => Sub::Config(ConfigArgs::from_matches(m)?),
            "terminfo" => Sub::Terminfo(TerminfoCmd::from_matches(m)?),
            "gpu" => Sub::Gpu,
            other => return Err(Error::new(ErrorKind::UnknownSubcommand, format!("error: unrecognized subcommand '{other}'\n"))),
        })
    }
}
