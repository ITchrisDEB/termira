//! `plugin` subcommand: `list` the script plugins of the plugin directory, `check FILE` one file (docs/PLUGINS.md).

use std::process::ExitCode;

use termira_cli::{Cli, PluginCmd};
use termira_plugin::Runtime;

use crate::app::{plugin_dir, plugin_limits};
use crate::{EXIT_ERROR, EXIT_USAGE, load_config};

pub(crate) fn run(cli: &Cli, cmd: &PluginCmd) -> ExitCode {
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
                println!("{}: valid, but it defines no handler (on_start, on_command_end, on_title, on_bell, on_output_line)", file.display());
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
    }
}
