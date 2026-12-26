//! Definition of `termira msg`: commands that control a running instance.

use termira_args::validators::number;
use termira_args::{Arg, Command, ValueHint};

use crate::enums::{BroadcastArg, DirArg, SplitArg};

/// Pane selection options (`TargetArgs`).
fn target() -> Vec<Arg> {
    vec![
        Arg::new("pane")
            .long("pane")
            .value()
            .value_name("ID")
            .validate(number::<u64>)
            .conflicts(&["pane_title", "in_group", "all"])
            .help("Pane id (see `msg list`; inside a pane, $TERMIRA_PANE is the default)"),
        Arg::new("pane_title")
            .long("pane-title")
            .value()
            .value_name("TITLE")
            .conflicts(&["in_group", "all"])
            .help("Pane whose title matches exactly"),
        Arg::new("in_group")
            .long("in-group")
            .value()
            .value_name("GROUP")
            .conflicts(&["all"])
            .help("Every pane of this broadcast group"),
        Arg::new("all").long("all").help("Every pane of every tab"),
    ]
}

/// Options for a new terminal (`SpawnArgs`).
fn spawn() -> Vec<Arg> {
    vec![
        Arg::new("profile").short('p').long("profile").value().value_name("NAME").help("Profile for the new terminal"),
        Arg::new("cwd").long("cwd").value().value_name("DIR").hint(ValueHint::Dir).help("Working directory"),
        Arg::new("command").short('e').long("cmd").value().value_name("COMMAND").help("Command to run (through `sh -c`)"),
        Arg::new("title").short('T').long("title").value().value_name("TITLE").help("Title of the pane"),
        Arg::new("group").long("group").value().value_name("GROUP").help("Broadcast group of the pane"),
    ]
}

fn direction() -> Arg {
    Arg::new("direction").positional().required().help("Direction relative to the pane").values_of::<DirArg>()
}

pub fn msg() -> Command {
    let c = |name, about| Command::new(name).about(about);
    Command::new("msg")
        .about("Control a running termira instance (list panes, split, send text, read output...)")
        .visible_alias("remote")
        .subcommand_required()
        .arg_required_else_help()
        .arg(
            Arg::new("timeout")
                .long("timeout")
                .value()
                .value_name("SECONDS")
                .default("5")
                .global()
                .validate(number::<u64>)
                .help("Seconds to wait for the instance to answer"),
        )
        .subcommand(c("ping", "Check that an instance is running and print its version"))
        .subcommand(c("list", "List the panes (id, tab, title, directory, group, size)").arg(Arg::new("json").long("json").help("Output JSON instead of a table")))
        .subcommand(c("new-tab", "Open a new tab").args(spawn()))
        .subcommand(c("new-window", "Open a new window in this process").args(spawn()))
        .subcommand(
            c("split", "Split a pane. `horizontal` stacks panes top/bottom, `vertical` puts them side by side")
                .arg(Arg::new("orientation").positional().required().help("Split orientation").values_of::<SplitArg>())
                .args(target())
                .args(spawn()),
        )
        .subcommand(c("focus", "Focus a pane").args(target()))
        .subcommand(c("focus-direction", "Move the focus to the neighbouring pane in a direction").arg(direction()))
        .subcommand(
            c("send-text", "Type text into one or several panes. `\\n`, `\\t`, `\\e` and `\\\\` escapes are interpreted")
                .arg(Arg::new("text").positional().required().help("Text to send"))
                .arg(Arg::new("enter").short('n').long("enter").help("Append a newline (press Enter)"))
                .args(target()),
        )
        .subcommand(
            c("get-text", "Print the visible text of a pane (or its scrollback)")
                .args(target())
                .arg(Arg::new("scrollback").long("scrollback").help("Include the scrollback history"))
                .arg(Arg::new("lines").long("lines").value().value_name("N").validate(number::<usize>).help("Only the last N lines")),
        )
        .subcommand(
            c("set-title", "Set the title of a pane").arg(Arg::new("title").positional().required().help("New title of the pane")).args(target()),
        )
        .subcommand(
            c("set-group", "Put a pane into a broadcast group (omit GROUP to remove it from its group)")
                .arg(Arg::new("group").positional().help("Broadcast group name; omit to leave the group"))
                .args(target()),
        )
        .subcommand(c("close", "Close a pane").args(target()))
        .subcommand(c("close-tab", "Close the current tab"))
        .subcommand(c("zoom", "Toggle zoom of a pane").args(target()))
        .subcommand(c("script", "Run a file of msg commands, one per line (# comments, `sleep SECONDS`, quotes allowed); stops at the first failure").arg(Arg::new("file").positional().required().help("File of msg commands, one per line").hint(ValueHint::File)))
        .subcommand(c("plugin", "Run a plugin from [[plugins]] by name, with the context of the active pane").arg(Arg::new("name").positional().required().help("Name of the plugin in [[plugins]]")))
        .subcommand(
            c("script-attach", "Attach a script plugin (.rhai) to panes: it then gets the events of those panes only (--detach: undo)")
                .arg(Arg::new("name").positional().required().help("Plugin name: its file name without .rhai (see `termira plugin list`)"))
                .arg(Arg::new("detach").long("detach").help("Detach the plugin instead (it gets every pane's events again when no pane or profile keeps it)"))
                .args(target()),
        )
        .subcommand(c("tmux-attach", "Attach a tmux session in control mode: each tmux window becomes a tab").arg(Arg::new("session").positional().value_name("SESSION").help("tmux session to attach; omit for the default session")))
        .subcommand(
            c("connect", "Open a saved connection (SSH, serial or command, from connections.toml) in a new tab")
                .arg(Arg::new("id").positional().required().help("Identifier of the pane or domain to connect to"))
                .arg(Arg::new("sftp").long("sftp").help("Open the system sftp client instead (SSH connections only)")),
        )
        .subcommand(
            c("layout", "Open a named layout from the configuration in new tab(s)").arg(Arg::new("name").positional().required().help("Layout name (see `termira config list-layouts`)")),
        )
        .subcommand(
            c("broadcast", "Choose where typed input is broadcast")
                .arg(Arg::new("mode").positional().required().help("Broadcast mode").values_of::<BroadcastArg>()),
        )
        .subcommand(
            c("readonly", "Make a pane read-only (ignore keyboard input) or writable again")
                .arg(Arg::new("state").positional().required().choices(&["on", "off"]).help("`on` or `off`"))
                .args(target()),
        )
        .subcommand(
            c("overlay-key", "Send one key to the open global search overlay, context menu or settings window (text:abc, enter, escape, down, up, pagedown, pageup, backspace, alt+c, alt+r); prints its state, no keyboard needed")
                .arg(Arg::new("key").positional().required().help("Key to send: text:abc, enter, escape, down, up, pagedown, pageup, backspace, alt+c, alt+r")),
        )
        .subcommand(
            c("set-tab-title", "Set the title of the active tab (omit TITLE for automatic titles)")
                .arg(Arg::new("title").positional().help("Tab title; omit for an automatic title")),
        )
        .subcommand(
            c("set-status", "Set the text of the status bar, replacing its template for that side (--clear: back to the templates)")
                .arg(Arg::new("left").long("left").value().value_name("TEXT").help("Text of the left part"))
                .arg(Arg::new("right").long("right").value().value_name("TEXT").help("Text of the right part"))
                .arg(Arg::new("clear").long("clear").help("Use the templates of [window.status_bar] again for both sides")),
        )
        .subcommand(
            c("set-window-title", "Set the window title (omit TITLE for automatic titles)").arg(Arg::new("title").positional().help("Window title; omit for automatic titles")),
        )
        .subcommand(c("move-pane-to-new-tab", "Move a pane into a tab of its own").args(target()))
        .subcommand(
            c("adjust-pane-size", "Move the divider next to a pane, like WezTerm's `cli adjust-pane-size`")
                .arg(direction())
                .arg(
                    Arg::new("amount")
                        .long("amount")
                        .value()
                        .value_name("AMOUNT")
                        .default("1")
                        .validate(number::<u16>)
                        .help("Amount in terminal cells"),
                )
                .args(target()),
        )
        .subcommand(
            c(
                "notice",
                "Mark the tab of a pane: it gets a dot while in the background. Defaults to the pane this runs in, so agents and long builds can call it when they finish",
            )
            .arg(Arg::new("text").long("text").value().value_name("TEXT").help("Message of the notice (with --state, recorded by the agent tracking)"))
            .arg(Arg::new("state").long("state").value().value_name("STATE").help("Agent state: working, waiting, done, failed"))
            .arg(Arg::new("title").long("title").value().value_name("TITLE").help("Title of the notice"))
            .args(target()),
        )
        .subcommand(
            c("action", "Run any bindable action by name (see `termira config list-actions`)")
                .arg(Arg::new("name").positional().required().help("Action name")),
        )
        .subcommand(c("reload-config", "Reload the configuration file"))
        .subcommand(c("save-session", "Save the session now"))
        .subcommand(c("quit", "Quit the running instance"))
}
