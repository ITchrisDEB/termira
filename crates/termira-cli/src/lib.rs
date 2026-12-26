//! The complete command line of termira.
//!
//! Kept in its own crate so that the binary, the man-page generator, the shell
//! completions and the tests all use one single definition. The parser itself is
//! `termira-args` (no third-party dependency).

mod build;
pub mod config_cmd;
mod enums;
mod geometry;
mod integration;
pub mod man;
mod man_config;
mod man_sections;
mod msg;
mod spec_cli;
mod spec_msg;
mod spec_sub;
mod sub;
pub mod terminfo_cmd;
mod text;

use std::path::PathBuf;

use termira_args::{Command, Error, Matches};

pub use config_cmd::{ConfigArgs, ConfigCmd};
pub use enums::{BroadcastArg, ColorModeArg, DirArg, ShellArg, SplitArg};
pub use geometry::{parse_geometry, Geometry};
pub use integration::{shell_integration, BASH_INTEGRATION, FISH_INTEGRATION, ZSH_INTEGRATION};
pub use msg::{MsgArgs, MsgCommand, SpawnArgs, TargetArgs};
pub use sub::{KeeperCmd, MuxCmd, PluginCmd, Sub, TlsOpts};
pub use terminfo_cmd::TerminfoCmd;
pub use text::unescape;
pub use termira_args::{Parser, Shell, ValueEnum};

use build::{path, string, strings, variant};

pub const ABOUT: &str = "A tiling terminal emulator written in pure Rust";

pub const LONG_ABOUT: &str = "\
termira arranges several terminals in one window: tabs, recursive splits, drag-able \
dividers, input broadcasting to groups of panes, named layouts and session restore. \
It is a from-scratch Rust re-implementation of Terminator that also answers long-standing \
requests from its community: native Wayland and X11, find with highlight of all matches, \
mouse-less selection, hints for URLs and paths, jump between shell prompts, a command palette, \
multiple key bindings per action, automatic light/dark theme, minimum-contrast enforcement, \
saved sessions, a remote-control interface (`termira msg`) and a documented TOML \
configuration with strict validation. The terminal core has no third-party dependency \
except libc.";

pub const AFTER_HELP: &str = "\
Examples:
  termira                              open a window with the default profile
  termira -l dev                       start the layout named `dev` from the config
  termira -p root -T Admin             use profile `root`, window title `Admin`
  termira -- htop                      run htop instead of the shell
  termira --working-directory /srv -- ls -la
  termira msg split vertical --cmd htop   split the focused pane of the running instance
  termira msg send-text --in-group web 'sudo systemctl restart nginx\\n'
  termira config validate               validate the configuration and exit

See termira(1) and termira.toml(5) for the full documentation.";

#[derive(Debug, Clone)]
pub struct Cli {
    // ---- window -----------------------------------------------------------------
    /// Start with a maximised window.
    pub maximise: bool,
    /// Start in full screen.
    pub fullscreen: bool,
    /// Remove the window decorations (title bar and borders).
    pub borderless: bool,
    /// Start with the window hidden.
    pub hidden: bool,
    /// Keep the window above all others.
    pub always_on_top: bool,
    /// Drop-down ("quake") mode.
    pub quake: bool,
    /// Set the window title.
    pub title: Option<String>,
    /// Window geometry as WIDTHxHEIGHT[+X+Y] in pixels.
    pub geometry: Option<Geometry>,
    /// Set the window role (WM_WINDOW_ROLE).
    pub role: Option<String>,
    /// Set the application id / WM_CLASS.
    pub classname: Option<String>,
    /// Window icon name or file.
    pub icon: Option<String>,
    /// Background opacity 0.0-1.0 (overrides the profile).
    pub opacity: Option<f32>,

    // ---- content ----------------------------------------------------------------
    /// Profile to use for the first terminal.
    pub profile: Option<String>,
    /// Start a named layout from the configuration.
    pub layout: Option<String>,
    /// Choose the layout interactively on start-up.
    pub select_layout: bool,
    /// Open the new terminal as a tab in the running instance.
    pub new_tab: bool,
    /// Split the focused pane of the running instance.
    pub split: Option<SplitArg>,
    /// Run COMMAND through the shell (`sh -c`).
    pub command: Option<String>,
    /// Initial working directory.
    pub working_directory: Option<PathBuf>,
    /// Put the first terminal in a broadcast group.
    pub group: Option<String>,
    /// Start with input broadcast enabled.
    pub broadcast: Option<BroadcastArg>,
    /// Restore the previous session.
    pub restore: bool,
    /// Do not restore the previous session.
    pub no_restore: bool,
    /// Make the terminals of this window persistent.
    pub persistent: bool,
    /// Open the first terminal in this remote mux domain.
    pub domain: Option<String>,
    /// Load a saved session file instead of the default one.
    pub session: Option<PathBuf>,

    // ---- appearance overrides ---------------------------------------------------
    /// Colour theme.
    pub theme: Option<String>,
    /// Force the light or dark variant.
    pub color_mode: Option<ColorModeArg>,
    /// Font family.
    pub font: Option<String>,
    /// Font size in points.
    pub font_size: Option<f32>,

    // ---- configuration ----------------------------------------------------------
    /// Use this configuration file (also `$TERMIRA_CONFIG`).
    pub config: Option<PathBuf>,
    /// Do not talk to a running instance.
    pub no_ipc: bool,
    /// Control socket path (also `$TERMIRA_SOCKET`).
    pub socket: Option<PathBuf>,
    /// Log verbosity: number of `-d`.
    pub debug: u8,
    /// Write logs to FILE instead of stderr.
    pub log_file: Option<PathBuf>,
    /// Use the software renderer.
    pub software_rendering: bool,

    // ---- information (print and exit) -------------------------------------------

    /// Program and arguments to run (after `--`).
    pub trailing: Vec<String>,

    pub subcommand: Option<Sub>,
}

impl Parser for Cli {
    fn command() -> Command {
        spec_cli::command()
    }

    fn from_matches(m: &Matches) -> Result<Self, Error> {
        let subcommand = match m.subcommand() {
            Some((name, sm)) => Some(Sub::from_matches(name, sm)?),
            None => None,
        };
        Ok(Cli {
            maximise: m.flag("maximise"),
            fullscreen: m.flag("fullscreen"),
            borderless: m.flag("borderless"),
            hidden: m.flag("hidden"),
            always_on_top: m.flag("always_on_top"),
            quake: m.flag("quake"),
            title: string(m, "title"),
            geometry: m.get("geometry").and_then(|g| parse_geometry(g).ok()),
            role: string(m, "role"),
            classname: string(m, "classname"),
            icon: string(m, "icon"),
            opacity: m.parsed("opacity")?,
            profile: string(m, "profile"),
            layout: string(m, "layout"),
            select_layout: m.flag("select_layout"),
            new_tab: m.flag("new_tab"),
            split: variant(m, "split")?,
            command: string(m, "command"),
            working_directory: path(m, "working_directory"),
            group: string(m, "group"),
            broadcast: variant(m, "broadcast")?,
            restore: m.flag("restore"),
            no_restore: m.flag("no_restore"),
            persistent: m.flag("persistent"),
            domain: string(m, "domain"),
            session: path(m, "session"),
            theme: string(m, "theme"),
            color_mode: variant(m, "color_mode")?,
            font: string(m, "font"),
            font_size: m.parsed("font_size")?,
            config: path(m, "config"),
            no_ipc: m.flag("no_ipc"),
            socket: path(m, "socket"),
            debug: m.count("debug"),
            log_file: path(m, "log_file"),
            software_rendering: m.flag("software_rendering"),
            trailing: strings(m, "trailing"),
            subcommand,
        })
    }
}

impl Cli {
    /// Parse `std::env::args()`; on error, or for `--help` / `--version`, print the
    /// message and exit the process (exit code 2 for a usage error).
    pub fn parse() -> Cli {
        <Cli as Parser>::parse()
    }

    /// Parse a list of arguments whose first item is the program name.
    pub fn try_parse_from<I, T>(args: I) -> Result<Cli, Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        <Cli as Parser>::try_parse_from(args)
    }

    /// Full command definition (for help, man pages, and completions).
    pub fn command() -> Command {
        <Cli as Parser>::command()
    }

    /// Command to run for the first terminal: `--` takes precedence over `-e`.
    pub fn program(&self) -> Option<Vec<String>> {
        if !self.trailing.is_empty() {
            Some(self.trailing.clone())
        } else {
            self.command.as_ref().map(|c| vec!["sh".to_string(), "-c".to_string(), c.clone()])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::parse_geometry;
    use termira_ipc::{Request, Target};
    use termira_layout::Orientation;

    fn parse(args: &[&str]) -> Cli {
        let mut v = vec!["termira"];
        v.extend_from_slice(args);
        Cli::try_parse_from(v).unwrap()
    }

    /// No duplicates: within one command, two options (own or inherited) must not mean the same thing.
    #[test]
    fn no_duplicate_options() {
        let mut dups = Vec::new();
        Cli::command().walk(&mut |path, cmd, inherited| {
            let mut seen: Vec<(&str, String)> = Vec::new();
            for a in cmd.args.iter().chain(inherited.iter().copied()).filter(|a| a.long.is_some()) {
                let name = a.long.unwrap_or_default();
                let help = a.help.trim().to_lowercase();
                if let Some((other, _)) = seen.iter().find(|(_, h)| *h == help && !help.is_empty()) {
                    dups.push(format!("{}: --{name} and --{other}: \"{help}\"", path.join(" ")));
                }
                seen.push((name, help));
            }
        });
        assert!(dups.is_empty(), "duplicate options: {dups:#?}");
    }

    #[test]
    fn definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn window_flags() {
        let c = parse(&["-m", "-b", "-T", "Hi", "--geometry", "800x600+10-20", "-p", "root", "-l", "dev"]);
        assert!(c.maximise && c.borderless);
        assert_eq!(c.title.as_deref(), Some("Hi"));
        let g = c.geometry.unwrap();
        assert_eq!((g.width, g.height, g.x, g.y), (800, 600, Some(10), Some(-20)));
        assert_eq!(c.profile.as_deref(), Some("root"));
        assert_eq!(c.layout.as_deref(), Some("dev"));
    }

    #[test]
    fn program_forms() {
        let c = parse(&["-e", "echo hi"]);
        assert_eq!(c.program().unwrap(), vec!["sh", "-c", "echo hi"]);
        let c = parse(&["--", "vim", "file"]);
        assert_eq!(c.program().unwrap(), vec!["vim", "file"]);
    }

    #[test]
    fn compat_aliases() {
        assert!(parse(&["--no-dbus"]).no_ipc);
        assert!(parse(&["-u"]).no_ipc);
        assert_eq!(parse(&["--app-id", "x"]).classname.as_deref(), Some("x"));
    }

    #[test]
    fn geometry_errors() {
        assert!(parse_geometry("800").is_err());
        assert!(parse_geometry("0x10").is_err());
        assert_eq!(parse_geometry("80x24").unwrap().x, None);
    }

    #[test]
    fn opacity_range() {
        assert!(Cli::try_parse_from(["termira", "--opacity", "1.5"]).is_err());
        assert_eq!(parse(&["--opacity", "0.8"]).opacity, Some(0.8));
    }

    #[test]
    fn msg_to_request() {
        let c = parse(&["msg", "split", "vertical", "--in-group", "web", "-e", "htop"]);
        match c.subcommand.unwrap() {
            Sub::Msg(m) => match m.command.to_request() {
                Request::Split { target, orientation, opts } => {
                    assert_eq!(target, Target::Group("web".into()));
                    assert_eq!(orientation, Orientation::Vertical);
                    assert_eq!(opts.command.as_deref(), Some("htop"));
                }
                other => panic!("{other:?}"),
            },
            _ => panic!(),
        }
        let c = parse(&["remote", "send-text", "-n", "ls\\t", "--all"]);
        match c.subcommand.unwrap() {
            Sub::Msg(m) => assert_eq!(
                m.command.to_request(),
                Request::SendText { target: Target::All, text: "ls\t\r".into() }
            ),
            _ => panic!(),
        }
    }

    #[test]
    fn set_status_forms() {
        let req = |args: &[&str]| match parse(args).subcommand.unwrap() {
            Sub::Msg(m) => m.command.to_request(),
            _ => panic!(),
        };
        assert_eq!(req(&["msg", "set-status", "--left", "L"]), Request::SetStatus { left: Some("L".into()), right: None, clear: false });
        assert_eq!(req(&["msg", "set-status", "--right", "R", "--left", ""]), Request::SetStatus { left: Some(String::new()), right: Some("R".into()), clear: false });
        assert_eq!(req(&["msg", "set-status", "--clear"]), Request::SetStatus { left: None, right: None, clear: true });
        assert_eq!(req(&["msg", "script-attach", "watch", "--pane", "4"]), Request::ScriptAttach { target: Target::Id(4), name: "watch".into(), detach: false });
        assert_eq!(req(&["msg", "script-attach", "--detach", "watch", "--all"]), Request::ScriptAttach { target: Target::All, name: "watch".into(), detach: true });
        // Nothing to do is an error, not a silent no-op.
        assert!(Cli::try_parse_from(["termira", "msg", "set-status"]).is_err());
    }

    #[test]
    fn target_conflicts() {
        assert!(Cli::try_parse_from(["termira", "msg", "close", "--pane", "1", "--all"]).is_err());
    }

    #[test]
    fn global_msg_options_and_defaults() {
        let c = parse(&["msg", "--timeout", "9", "ping"]);
        match c.subcommand.unwrap() {
            Sub::Msg(m) => assert_eq!((m.timeout, m.socket), (9, None)),
            _ => panic!(),
        }
        match parse(&["msg", "ping", "--timeout", "2"]).subcommand.unwrap() {
            Sub::Msg(m) => assert_eq!(m.timeout, 2),
            _ => panic!(),
        }
        match parse(&["msg", "ping"]).subcommand.unwrap() {
            Sub::Msg(m) => assert_eq!(m.timeout, 5),
            _ => panic!(),
        }
    }

    #[test]
    fn typo_gets_a_suggestion() {
        let e = Cli::try_parse_from(["termira", "--maximize"]).unwrap_err();
        assert!(e.to_string().contains("did you mean '--maximise'?"), "{e}");
        let e = Cli::try_parse_from(["termira", "--split", "horizontl"]).unwrap_err();
        assert!(e.to_string().contains("did you mean 'horizontal'?"), "{e}");
    }

    #[test]
    fn terminfo_install_is_routed() {
        assert!(matches!(parse(&["terminfo", "install"]).subcommand, Some(Sub::Terminfo(TerminfoCmd::Install))));
        assert!(Cli::try_parse_from(["termira", "terminfo"]).is_err());
    }

    #[test]
    fn keeper_and_misc_subcommands() {
        match parse(&["keeper", "attach", "-c", "work", "--", "htop", "-d"]).subcommand.unwrap() {
            Sub::Keeper { cmd: KeeperCmd::Attach { name, create, command, .. } } => {
                assert_eq!((name.as_str(), create), ("work", true));
                assert_eq!(command, ["htop", "-d"]);
            }
            _ => panic!(),
        }
        assert!(matches!(parse(&["completions", "elvish"]).subcommand, Some(Sub::Completions { shell: Shell::Elvish })));
        assert!(Cli::try_parse_from(["termira", "-m", "man"]).is_err());
        assert!(Cli::try_parse_from(["termira", "keeper"]).is_err());
    }
}
