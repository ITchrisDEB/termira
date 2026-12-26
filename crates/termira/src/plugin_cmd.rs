//! `plugin` subcommand: `list` the script plugins of the plugin directory, `check FILE` one file, `run FILE EVENT [ARG]...` one
//! handler (effects printed, nothing applied), `api` the plugin API (docs/PLUGINS.md, docs/PLUGIN_API.md).

use std::process::ExitCode;

use termira_cli::{Cli, PluginCmd};
use termira_plugin::{Event, PaneContext, Runtime};

use crate::app::{plugin_dir, plugin_limits};
use crate::{EXIT_ERROR, EXIT_USAGE, load_config};

pub(crate) fn run(cli: &Cli, cmd: &PluginCmd) -> ExitCode {
    if let PluginCmd::Api = cmd {
        print!("{}", termira_plugin::api_markdown());
        return ExitCode::SUCCESS;
    }
    let cfg = match load_config(cli) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("termira: {e}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let mut rt = Runtime::new(plugin_limits(&cfg));
    match cmd {
        PluginCmd::List => {
            let dir = plugin_dir(&cfg);
            if !cfg.scripting.enabled {
                eprintln!("note: [scripting] enabled = false, the plugins below are not run");
            }
            let (_, errors) = rt.load_dir(&dir);
            println!("directory: {}", dir.display());
            let list = rt.list();
            if list.is_empty() {
                println!("no plugin");
            }
            for p in list {
                println!("{:20} {}  [{}]", p.name, p.path.display(), p.handlers.join(", "));
            }
            for e in &errors {
                eprintln!("error: {e}");
            }
            if errors.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(EXIT_ERROR) }
        }
        PluginCmd::Check { file } => match rt.check_file(file) {
            Ok(h) if h.is_empty() => {
                let all: Vec<&str> = termira_plugin::HANDLERS.iter().map(|(n, _)| *n).collect();
                println!("{}: valid, but it defines no handler ({})", file.display(), all.join(", "));
                ExitCode::SUCCESS
            }
            Ok(h) => {
                println!("{}: valid, handles {}", file.display(), h.join(", "));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{}: {e}", file.display());
                ExitCode::from(EXIT_USAGE)
            }
        },
        PluginCmd::Run { file, event, args, cwd, title, profile } => {
            let ev = match Event::parse(event, args) {
                Ok(e) => e,
                Err(e) => {
                    eprintln!("termira: {e}");
                    return ExitCode::from(EXIT_USAGE);
                }
            };
            let ctx = PaneContext {
                pane_id: 1,
                cwd: cwd.clone().unwrap_or_else(|| std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()),
                title: title.clone().unwrap_or_default(),
                profile: profile.clone().unwrap_or_else(|| cfg.default_profile.clone()),
            };
            match rt.run_once(file, &ev, &ctx) {
                Ok(fx) => {
                    if fx.is_empty() {
                        println!("no effect");
                    }
                    for e in fx {
                        println!("{}", describe(&e));
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{}: {e}", file.display());
                    ExitCode::from(EXIT_ERROR)
                }
            }
        }
        PluginCmd::Api => ExitCode::SUCCESS,
    }
}

/// One line per effect, as the call that asked for it.
fn describe(e: &termira_plugin::Effect) -> String {
    use termira_plugin::Effect as E;
    let q = |s: &str| format!("{s:?}");
    match e {
        E::Notify(m) => format!("notify({})", q(m)),
        E::Action(a) => format!("run_action({})", q(a)),
        E::Badge(t) => format!("set_badge({})", q(t)),
        E::SendText(t) => format!("send_text({})", q(t)),
        E::Log(m) => format!("log({})", q(m)),
        E::Title(t) => format!("set_title({})", q(t)),
        E::TabTitle(t) => format!("set_tab_title({})", q(t)),
        E::Status(l, r) => format!("set_status({}, {})", q(l), q(r)),
        E::Split(d) => format!("split({})", q(d)),
        E::NewTab => "new_tab()".into(),
        E::SetProfile(n) => format!("set_profile({})", q(n)),
        E::OpenLayout(n) => format!("open_layout({})", q(n)),
    }
}
