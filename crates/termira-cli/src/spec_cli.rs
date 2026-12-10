//! Definition of the root command: window, terminal, appearance,
//! configuration, and information options.

use termira_args::validators::number;
use termira_args::{Arg, Command, ValueHint};

use crate::geometry::{parse_geometry, parse_unit};
use crate::{enums, spec_sub, ABOUT, AFTER_HELP, LONG_ABOUT};

/// Boolean option.
fn flag(id: &'static str, heading: &'static str, help: &'static str) -> Arg {
    Arg::new(id).long(id_to_long(id)).heading(heading).help(help)
}

/// Option that takes a value.
fn val(id: &'static str, name: &'static str, heading: &'static str, help: &'static str) -> Arg {
    Arg::new(id).long(id_to_long(id)).value().value_name(name).heading(heading).help(help)
}

/// Long name of an identifier: underscores become hyphens (closed table, no allocation).
fn id_to_long(id: &'static str) -> &'static str {
    match id {
        "always_on_top" => "always-on-top",
        "select_layout" => "select-layout",
        "new_tab" => "new-tab",
        "working_directory" => "working-directory",
        "no_restore" => "no-restore",
        "color_mode" => "color-mode",
        "font_size" => "font-size",
        "log_file" => "log-file",
        "software_rendering" => "software-rendering",
        other => other,
    }
}

fn window() -> Vec<Arg> {
    const H: &str = "Window";
    vec![
        flag("maximise", H, "Start with a maximised window").short('m'),
        flag("fullscreen", H, "Start in full screen").short('f'),
        flag("borderless", H, "Remove the window decorations (title bar and borders)").short('b'),
        flag("hidden", H, "Start with the window hidden (show it later with `msg action toggle-window`)").short('H'),
        flag("always_on_top", H, "Keep the window above all others"),
        flag(
            "quake",
            H,
            "Drop-down (\"quake\") mode: window docked to the top edge of the screen, toggled by a second invocation of `termira --quake`",
        ),
        val("title", "TITLE", H, "Set the window title").short('T'),
        val("geometry", "GEOMETRY", H, "Window geometry as WIDTHxHEIGHT[+X+Y] in pixels, e.g. 1200x800+100+50")
            .validate(|s| parse_geometry(s).map(|_| ())),
        val("role", "ROLE", H, "Set the window role (WM_WINDOW_ROLE)").short('r'),
        val("classname", "NAME", H, "Set the application id / WM_CLASS (default: termira)").short('c').alias("app-id"),
        val("icon", "ICON", H, "Window icon name or file").short('i'),
        val("opacity", "FRACTION", H, "Background opacity 0.0-1.0 (overrides the profile)").validate(|s| parse_unit(s).map(|_| ())),
    ]
}

fn terminals() -> Vec<Arg> {
    const H: &str = "Terminals";
    vec![
        val("profile", "NAME", H, "Profile to use for the first terminal").short('p'),
        val("layout", "NAME", H, "Start a named layout from the configuration").short('l'),
        flag("select_layout", H, "Choose the layout interactively on start-up").short('s'),
        flag("new_tab", H, "Open the new terminal as a tab in the running instance instead of a new window").short('t'),
        val(
            "split",
            "ORIENTATION",
            H,
            "Split the focused pane of the running instance (`horizontal` = top/bottom, `vertical` = left/right) instead of opening a window",
        )
        .values_of::<enums::SplitArg>(),
        val("command", "COMMAND", H, "Run COMMAND through the shell (`sh -c`) instead of the login shell").short('e'),
        val("working_directory", "DIR", H, "Initial working directory").hint(ValueHint::Dir),
        val("group", "GROUP", H, "Put the first terminal in a broadcast group"),
        val("broadcast", "MODE", H, "Start with input broadcast enabled").values_of::<enums::BroadcastArg>(),
        flag("restore", H, "Restore the previous session (tabs, splits, scrollback; directories with session.restore_cwd)").overrides(&["no_restore"]),
        flag("no_restore", H, "Do not restore the previous session even if the configuration enables it").overrides(&["restore"]),
        flag(
            "persistent",
            H,
            "Make the terminals of this window persistent: they keep running when the window closes and are re-attached by `--restore` (see `termira keeper`)",
        ),
        val("domain", "NAME", H, "Open the first terminal in the remote mux domain NAME (`[[domains]]` of the configuration, reached through the system `ssh`)"),
        val("session", "FILE", H, "Load a saved session file instead of the default one").hint(ValueHint::File),
    ]
}

fn appearance() -> Vec<Arg> {
    const H: &str = "Appearance";
    vec![
        val("theme", "NAME", H, "Colour theme (built-in or from the configuration); see `termira config list-themes`"),
        val("color_mode", "MODE", H, "Force the light or dark variant instead of following the desktop")
            .values_of::<enums::ColorModeArg>(),
        val("font", "FAMILY", H, "Font family (overrides the profile)"),
        val("font_size", "POINTS", H, "Font size in points (overrides the profile)").validate(number::<f32>),
    ]
}

fn configuration() -> Vec<Arg> {
    const H: &str = "Configuration";
    vec![
        val("config", "FILE", H, "Use this configuration file instead of ~/.config/termira/config.toml")
            .short('g')
            .global()
            .env("TERMIRA_CONFIG")
            .hint(ValueHint::File),
        flag(
            "no_ipc",
            H,
            "Do not talk to a running instance; always start a standalone one and do not listen for `msg` commands. (`--no-dbus` is accepted for Terminator compatibility.)",
        )
        .long("no-ipc")
        .short('u')
        .alias("no-dbus"),
        val("socket", "PATH", H, "Control socket path (default: $XDG_RUNTIME_DIR/termira.sock)")
            .global()
            .env("TERMIRA_SOCKET")
            .hint(ValueHint::File),
        Arg::new("debug")
            .short('d')
            .long("debug")
            .count()
            .heading(H)
            .help("Increase log verbosity (-d info, -dd debug, -ddd trace). Logs go to stderr"),
        val("log_file", "FILE", H, "Write logs to FILE instead of stderr").hint(ValueHint::File),
        flag("software_rendering", H, "Use the software renderer even when the binary has GPU support (`--features gpu`)"),
    ]
}

/// The full `termira` command, including subcommands.
pub fn command() -> Command {
    let mut cmd = Command::new("termira")
        .about(ABOUT)
        .long_about(LONG_ABOUT)
        .after_help(AFTER_HELP)
        .version(env!("CARGO_PKG_VERSION"))
        .propagate_version()
        .args_conflict_with_subcommands();
    for group in [window(), terminals(), appearance(), configuration()] {
        cmd = cmd.args(group);
    }
    cmd = cmd.arg(Arg::new("trailing").last().value_name("CMD [ARG]...").help("Program and arguments to run (after `--`)"));
    for s in spec_sub::subcommands() {
        cmd = cmd.subcommand(s);
    }
    cmd.build()
}
