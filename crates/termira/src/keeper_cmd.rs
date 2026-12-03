//! `keeper` subcommand: manage persistent sessions (list, attach, stop).

use std::process::ExitCode;

use crate::{EXIT_ERROR, EXIT_USAGE};

pub(crate) fn keeper_cmd(cmd: &termira_cli::KeeperCmd) -> ExitCode {
    use termira_cli::KeeperCmd;
    use termira_term::keeper;
    match cmd {
        KeeperCmd::List => {
            let all = keeper::list();
            if all.is_empty() {
                eprintln!("no persistent session");
            }
            for k in all {
                println!("{:30} {:8} {}", k.name, if k.status.busy { "running" } else { "idle" }, k.status.foreground);
            }
            ExitCode::SUCCESS
        }
        KeeperCmd::Kill { name } => match keeper::kill(name) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("termira: {name}: {e}");
                ExitCode::from(EXIT_ERROR)
            }
        },
        KeeperCmd::Attach { name, create, cwd, command } => {
            if !keeper::valid_name(name) {
                eprintln!("termira: invalid session name `{name}`");
                return ExitCode::from(EXIT_USAGE);
            }
            if *create && keeper::probe(name).is_none() {
                let argv: Vec<std::ffi::OsString> = if command.is_empty() {
                    vec![std::env::var_os("SHELL").unwrap_or_else(termira_shell::detect::fallback_shell)]
                } else {
                    command.iter().map(Into::into).collect()
                };
                let (cols, rows) = (80, 24);
                let cfg = keeper::KeeperConfig {
                    name: name.clone(),
                    argv,
                    cwd: cwd.clone(),
                    env: vec![("TERM".into(), "xterm-256color".into()), ("COLORTERM".into(), "truecolor".into())],
                    cols,
                    rows,
                    cell_width: 0,
                    cell_height: 0,
                };
                let exe = std::env::current_exe().unwrap_or_else(|_| "termira".into());
                if let Err(e) = keeper::spawn_detached(&exe, &cfg) {
                    eprintln!("termira: cannot start the session: {e}");
                    return ExitCode::from(EXIT_ERROR);
                }
            }
            match keeper::attach_tty(name) {
                Ok(code) => ExitCode::from(code.unwrap_or(0).clamp(0, 255) as u8),
                Err(e) => {
                    eprintln!("termira: cannot attach `{name}`: {e}");
                    ExitCode::from(EXIT_ERROR)
                }
            }
        }
        KeeperCmd::Run { name, size, cwd, command } => {
            let n: Vec<u16> = size.split('x').filter_map(|v| v.parse().ok()).collect();
            let (cols, rows, cw, ch) = if n.len() == 4 { (n[0], n[1], n[2], n[3]) } else { (80, 24, 8, 16) };
            let cfg = keeper::KeeperConfig {
                name: name.clone(),
                argv: command.iter().map(Into::into).collect(),
                cwd: cwd.clone(),
                env: vec![],
                cols,
                rows,
                cell_width: cw,
                cell_height: ch,
            };
            match keeper::run(cfg) {
                Ok(_) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("termira: keeper: {e}");
                    ExitCode::from(EXIT_ERROR)
                }
            }
        }
    }
}
