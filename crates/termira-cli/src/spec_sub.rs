//! Definition of the subcommands other than `msg`: completions, keeper, shell-integration, man, config.

use termira_args::{Arg, Command, PossibleValue, Shell, ValueHint};

use crate::enums::ShellArg;
use crate::spec_msg;

pub fn subcommands() -> Vec<Command> {
    vec![spec_msg::msg(), completions(), keeper(), mux(), plugin(), shell_integration(), man(), config(), terminfo(), gpu()]
}

fn mux() -> Command {
    Command::new("mux")
        .about("Multiplexer daemon: sessions that outlive the window, local or over SSH")
        .subcommand_required()
        .arg_required_else_help()
        .subcommand(
            Command::new("daemon")
                .about("Run the multiplexer daemon in the foreground (it owns the PTYs and the terminal state)")
                .arg(Arg::new("listen-tls").long("listen-tls").value().value_name("ADDR").help("Also accept remote clients over TLS 1.3 on ADDR (host:port). A self-signed certificate is created on first run and its fingerprint is printed; clients pin it"))
                .arg(Arg::new("allow-client").long("allow-client").value().value_name("FINGERPRINTS").help("Comma-separated fingerprints of client certificates that are the owner (see `termira mux tls-id --client`); when set, a client certificate is mandatory")),
        )
        .subcommand(
            Command::new("proxy")
                .about("Bridge standard input/output to the local daemon (used by SSH domains: `ssh host termira mux proxy`)")
                .arg(Arg::new("guest").long("guest").help("Never supply the owner's token: for an SSH key given to a guest (`command=\"termira mux proxy --guest\"` in authorized_keys); the guest must present an invite")),
        )
        .subcommand(tls_args(Command::new("list").about("List the sessions of the local daemon, or of a remote one with --tls")).arg(Arg::new("client-cert").long("client-cert").help("Present this machine's client certificate (the daemon must list it with --allow-client)")))
        .subcommand(
            Command::new("tls-id")
                .about("Print the fingerprint of the daemon's TLS identity, creating it when missing")
                .arg(Arg::new("client").long("client").help("Use the client certificate of this machine instead of the daemon's")),
        )
        .subcommand(
            Command::new("tls-rotate")
                .about("Replace the TLS identity (new key and certificate) and print the new fingerprint; a running daemon serves the new server certificate from its next connection")
                .arg(Arg::new("client").long("client").help("Rotate the client certificate of this machine instead of the daemon's"))
                .arg(Arg::new("revoke-old").long("revoke-old").help("Also add the old fingerprint to the revocation list (useful for a client certificate)")),
        )
        .subcommand(
            Command::new("tls-revoke")
                .about("Add a client certificate fingerprint to the daemon's revocation list (effective at the next handshake, no restart), or show the list")
                .arg(Arg::new("fingerprint").positional().help("Fingerprint (SHA256:...) to revoke; without it the list is printed"))
                .arg(Arg::new("reason").long("reason").value().value_name("TEXT").help("Comment stored next to the fingerprint")),
        )
        .subcommand(
            Command::new("share")
                .about("Invite someone to a session (needs `general.share = true`); stays open to approve or refuse each join request")
                .arg(Arg::new("session").positional().required().help("Session to share"))
                .arg(Arg::new("rw").long("rw").help("Read-write guest (default: read-only viewer)"))
                .arg(Arg::new("ttl").long("ttl").value().value_name("SECONDS").default("900").help("Validity of the invite and of the guest access"))
                .arg(Arg::new("label").long("label").value().value_name("TEXT").help("Text shown in the approval prompt")),
        )
        .subcommand(Command::new("peers").about("List the pending invites and the guests of the local daemon"))
        .subcommand(
            Command::new("revoke")
                .about("Remove an invite or disconnect a guest (identifier from `termira mux peers`)")
                .arg(Arg::new("id").positional().required().help("Invite or guest identifier")),
        )
        .subcommand(
            tls_args(Command::new("join"))
                .about("Join a shared session as a guest, in this terminal (Ctrl+] leaves)")
                .arg(Arg::new("token").positional().required().help("Invite secret given by the host, or `-` to read it from $TERMIRA_JOIN_SECRET or stdin (an argument is visible in `ps`)"))
                .arg(Arg::new("ssh").long("ssh").value().value_name("HOST").help("Reach the daemon through `ssh HOST termira mux proxy` instead of the local socket")),
        )
}

/// Options shared by the commands that can reach a remote daemon over TLS.
fn tls_args(c: Command) -> Command {
    c.arg(Arg::new("tls").long("tls").value().value_name("ADDR").help("Reach a daemon started with --listen-tls at ADDR (host:port) instead of the local socket"))
        .arg(Arg::new("pin").long("pin").value().value_name("FINGERPRINT").help("Expected server fingerprint (SHA256:...); without it ~/.local/state/termira/mux/tls/known_hosts decides"))
        .arg(Arg::new("accept-new").long("accept-new").help("Trust and record the fingerprint of a server seen for the first time (a changed one is always refused)"))
}

fn plugin() -> Command {
    Command::new("plugin")
        .about("Script plugins (.rhai) of the in-process sandboxed runtime: list, check, run, api")
        .subcommand_required()
        .arg_required_else_help()
        .subcommand(Command::new("list").about("List the plugins of the plugin directory with the events they handle"))
        .subcommand(
            Command::new("check")
                .about("Compile a plugin file and run its top level under the sandbox limits (exit status 2 on error)")
                .arg(Arg::new("file").positional().required().value_name("FILE").hint(ValueHint::File).help("Plugin file to check")),
        )
        .subcommand(
            Command::new("run")
                .about("Run one event handler of a plugin file outside the window and print the effects it asks for (nothing is applied)")
                .arg(Arg::new("file").positional().required().value_name("FILE").hint(ValueHint::File).help("Plugin file"))
                .arg(Arg::new("event").positional().required().value_name("EVENT").help("Handler to call: on_start, on_title, on_cwd... (see `termira plugin api`)"))
                .arg(Arg::new("arg1").positional().value_name("ARG").help("First argument of the handler"))
                .arg(Arg::new("arg2").positional().value_name("ARG").help("Second argument"))
                .arg(Arg::new("arg3").positional().value_name("ARG").help("Third argument"))
                .arg(Arg::new("cwd").long("cwd").value().value_name("DIR").hint(ValueHint::Dir).help("What cwd() returns during the call"))
                .arg(Arg::new("title").long("title").value().value_name("TEXT").help("What title() returns during the call"))
                .arg(Arg::new("profile").long("profile").value().value_name("NAME").help("What profile() returns during the call (default: default)")),
        )
        .subcommand(Command::new("api").about("Print the plugin API (events, host functions, limits) as Markdown"))
}

fn terminfo() -> Command {
    Command::new("terminfo")
        .about("Manage the terminfo description `termira`")
        .subcommand_required()
        .arg_required_else_help()
        .subcommand(Command::new("install").about("Install the terminfo description `termira` in ~/.terminfo (needs `tic`)"))
}

fn completions() -> Command {
    Command::new("completions")
        .about("Print a shell completion script")
        .arg(Arg::new("shell").positional().required().help("Target shell").values_of::<Shell>())
}

fn shell_integration() -> Command {
    Command::new("shell-integration")
        .about(
            "Print the shell snippet that enables prompt navigation (OSC 133), `copy-last-output` and directory tracking (OSC 7). \
Add `eval \"$(termira shell-integration bash)\"` to your shell start-up file",
        )
        .arg(Arg::new("shell").positional().required().help("Target shell").values_of::<ShellArg>())
}

fn gpu() -> Command {
    Command::new("gpu").about("List the GPUs, the graphics API of each and whether the window can be translucent with it (opens a hidden window)")
}

fn man() -> Command {
    Command::new("man")
        .about("Generate the man pages (termira.1, termira-msg.1, termira.toml.5, ...)")
        .arg(
            Arg::new("dir")
                .short('o')
                .long("dir")
                .value()
                .value_name("DIR")
                .hint(ValueHint::Dir)
                .help("Write the pages into DIR instead of printing termira(1) on stdout"),
        )
}

fn keeper() -> Command {
    let cmd_arg = || Arg::new("command").last().value_name("CMD [ARG]...");
    Command::new("keeper")
        .about("Persistent terminals: shells that keep running when the window closes or SSH drops")
        .subcommand_required()
        .arg_required_else_help()
        .subcommand(Command::new("list").about("List the persistent sessions of this user"))
        .subcommand(
            Command::new("attach")
                .about(
                    "Attach the current terminal to a persistent session (Ctrl+] detaches). \
Works over `ssh -t host termira keeper attach --create NAME`",
                )
                .arg(Arg::new("name").positional().required().help("Session name (letters, digits, `.`, `_`, `-`)"))
                .arg(
                    Arg::new("create")
                        .short('c')
                        .long("create")
                        .help("Create the session first (running COMMAND or the login shell) when it does not exist"),
                )
                .arg(Arg::new("cwd").long("cwd").value().value_name("DIR").hint(ValueHint::Dir).help("Working directory for a newly created session"))
                .arg(cmd_arg().help("Program and arguments for a newly created session")),
        )
        .subcommand(
            Command::new("kill")
                .about("Terminate a persistent session and what runs in it")
                .arg(Arg::new("name").positional().required().help("Session name")),
        )
        .subcommand(
            Command::new("run")
                .about("Internal: run the daemon of a session (started by termira itself)")
                .hidden()
                .arg(Arg::new("name").long("name").value().required())
                .arg(Arg::new("size").long("size").value().default("80x24x8x16").help("COLSxROWSxCELLWxCELLH"))
                .arg(Arg::new("cwd").long("cwd").value().hint(ValueHint::Dir))
                .arg(cmd_arg()),
        )
}

fn config() -> Command {
    let key = || Arg::new("key").positional().required().value_name("KEY").help("Dotted key, for example profiles.default.color_mode or window.tab_bar");
    Command::new("config")
        .about("Inspect and edit the configuration file (validate, show, diff, get, set, path, init, import, list-*)")
        .subcommand_required()
        .arg_required_else_help()
        .subcommand(Command::new("validate").about("Validate the configuration file (exit status 2 when it is invalid)"))
        .subcommand(
            Command::new("show").about("Print the configuration").arg(
                Arg::new("effective")
                    .long("effective")
                    .help("Print the effective configuration (defaults merged with the file) instead of the file as written"),
            ),
        )
        .subcommand(Command::new("diff").about("Show how the configuration differs from the defaults"))
        .subcommand(Command::new("get").about("Print the value of one configuration key").arg(key()))
        .subcommand(
            Command::new("set")
                .about("Set one configuration key, keeping the rest of the file")
                .arg(key())
                .arg(Arg::new("value").positional().required().value_name("VALUE").help("New value, written as TOML")),
        )
        .subcommand(Command::new("path").about("Print the configuration file path"))
        .subcommand(Command::new("init").about("Write a commented starter configuration to the configuration path (never overwrites)"))
        .subcommand(
            Command::new("import")
                .about("Convert the configuration of another terminal to TOML on stdout, with a report of what has no equivalent")
                .arg(
                    Arg::new("format")
                        .positional()
                        .required()
                        .value_name("FORMAT")
                        .possible(["alacritty", "ghostty", "kitty", "iterm2", "terminator", "wezterm"].into_iter().map(PossibleValue::new).collect())
                        .help("Terminal the file comes from"),
                )
                .arg(
                    Arg::new("file")
                        .positional()
                        .value_name("FILE")
                        .hint(ValueHint::File)
                        .help("File to convert (default: the usual location of that terminal)"),
                ),
        )
        .subcommand(Command::new("list-profiles").about("List the configured profiles"))
        .subcommand(Command::new("list-layouts").about("List the configured layouts"))
        .subcommand(Command::new("list-actions").about("List every bindable action with its description"))
        .subcommand(Command::new("list-fonts").about("List the monospace fonts installed on this system"))
        .subcommand(Command::new("list-themes").about("List the built-in and configured themes"))
        .subcommand(Command::new("list-keys").about("List every key binding with the action it triggers"))
}
