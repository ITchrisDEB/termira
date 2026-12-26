//! termira: a tiling terminal emulator written in Rust.
#![allow(clippy::too_many_arguments)]

mod app;
#[cfg(all(unix, not(target_os = "macos")))]
mod blur;
#[cfg(all(unix, not(target_os = "macos")))]
mod display_libs;
#[cfg(all(unix, not(target_os = "macos")))]
mod dnd;
#[cfg(target_os = "linux")]
mod shm;
mod builtin;
mod clipboard;
mod font;
mod font_colr;
#[cfg(target_os = "macos")]
mod font_coretext;
#[cfg(feature = "cosmic")]
mod font_cosmic;
#[cfg(feature = "gpu")]
mod gpu;
#[cfg(feature = "gpu")]
mod shader;
#[cfg(all(test, feature = "gpu"))]
mod gpu_tests;
mod handler;
mod ime;
mod config_cmd;
mod git_head;
mod gpu_cmd;
mod plugin_cmd;
mod ipc_server;
mod keeper_cmd;
#[cfg(unix)]
mod mux_cmd;
mod msg;
mod render;
mod session_file;
mod ui;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

use termira_cli::{Cli, Sub};
use termira_config::Config;
use termira_ipc::{Request, Response};
use winit::event_loop::EventLoop;

use crate::app::{App, UserEvent};

pub(crate) const EXIT_ERROR: u8 = 1;
pub(crate) const EXIT_USAGE: u8 = 2;
pub(crate) const EXIT_REFUSED: u8 = 3;

pub(crate) fn config_path(cli: &Cli) -> PathBuf {
    cli.config.clone().unwrap_or_else(termira_config::default_path)
}

pub(crate) fn load_config(cli: &Cli) -> Result<Config, String> {
    let path = config_path(cli);
    // Opening a window brings a file written by an older termira to the current format (backup beside it, comments kept);
    // the subcommands only read it (old keys are understood in memory).
    if cli.subcommand.is_none() && path.exists() {
        match termira_config::migrate::migrate_file(&path) {
            Ok(Some(r)) => {
                let bak = r.backup.as_ref().map(|b| format!(", previous file kept as {}", b.display())).unwrap_or_default();
                eprintln!("termira: {} updated from format {} to {}{bak}", path.display(), r.from, r.to);
            }
            Ok(None) => {}
            // Not rewritten (newer format, syntax error): the load below says why.
            Err(_) => {}
        }
    }
    let c = if cli.config.is_some() || path.exists() {
        Config::load(&path).map_err(|e| e.to_string())?
    } else {
        Config::default()
    };
    // Validate the user hint rules with the real engine.
    let rules: Vec<(String, String)> = c.hints.rules.iter().map(|r| (r.name.clone(), r.regex.clone())).collect();
    termira_term::hints::Detector::new(&rules).map_err(|e| format!("[[hints.rules]]: {e}"))?;
    Ok(c)
}

pub(crate) fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
}


/// If an instance is running, forward what the user asked for. Returns Some(exit) when handled.
fn forward_to_running(cli: &Cli, cfg: &Config, socket: &std::path::Path) -> Option<ExitCode> {
    // A remote domain is not part of the forwarded options: it opens its own window.
    if cli.no_ipc || cli.domain.is_some() || !ipc_server::alive(socket) {
        return None;
    }
    let spawn = termira_ipc::SpawnOpts {
        profile: cli.profile.clone(),
        cwd: cli.working_directory.as_ref().map(|p| p.to_string_lossy().into_owned()),
        command: cli.program().map(|v| v.iter().map(|a| shell_words(a)).collect::<Vec<_>>().join(" ")),
        title: None,
        group: cli.group.clone(),
    };
    let req = if cli.quake {
        Request::Action { name: "toggle-window".into() }
    } else if let Some(s) = cli.split {
        Request::Split { target: termira_ipc::Target::Focused, orientation: s.into(), opts: spawn }
    } else if let Some(l) = &cli.layout {
        Request::Layout { name: l.clone() }
    } else if cli.new_tab || cfg.general.single_instance {
        Request::NewTab { opts: spawn }
    } else {
        return None;
    };
    Some(match termira_ipc::request(socket, &req, Duration::from_secs(5)) {
        Ok(Response::Error { message }) => {
            eprintln!("termira: {message}");
            ExitCode::from(EXIT_REFUSED)
        }
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("termira: {e}");
            ExitCode::from(EXIT_ERROR)
        }
    })
}

fn shell_words(a: &str) -> String {
    clipboard::shell_quote(a)
}

fn watch_config(path: PathBuf, proxy: winit::event_loop::EventLoopProxy<UserEvent>) {
    std::thread::Builder::new()
        .name("config-watch".into())
        .spawn(move || {
            let stamp = |p: &PathBuf| termira_config::watch_stamp(p);
            let mut last = stamp(&path);
            loop {
                std::thread::sleep(Duration::from_millis(1000));
                let now = stamp(&path);
                if now != last {
                    last = now;
                    if proxy.send_event(UserEvent::ConfigChanged).is_err() {
                        return;
                    }
                }
            }
        })
        .ok();
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match &cli.subcommand {
        Some(Sub::Msg(_)) => {
            if let Some(Sub::Msg(mut m)) = cli.subcommand {
                m.socket = cli.socket;
                return msg::msg(m);
            }
            unreachable!()
        }
        Some(Sub::Keeper { cmd }) => return keeper_cmd::keeper_cmd(cmd),
        #[cfg(unix)]
        Some(Sub::Mux { cmd }) => return mux_cmd::mux_cmd(cmd, &cli),
        Some(Sub::Plugin { cmd }) => return plugin_cmd::run(&cli, cmd),
        Some(Sub::Config(c)) => return config_cmd::run(&cli, c),
        Some(Sub::Terminfo(t)) => return termira_cli::terminfo_cmd::run(t),
        Some(Sub::Gpu) => return gpu_cmd::run(&cli),
        Some(Sub::Completions { shell }) => {
            out(&termira_cli::man::completion(*shell));
            return ExitCode::SUCCESS;
        }
        Some(Sub::ShellIntegration { shell }) => {
            out(termira_cli::shell_integration(*shell));
            return ExitCode::SUCCESS;
        }
        Some(Sub::Man { dir }) => {
            let pages = termira_cli::man::pages();
            return match dir {
                Some(d) => {
                    if let Err(e) = std::fs::create_dir_all(d) {
                        eprintln!("termira: {}: {e}", d.display());
                        return ExitCode::from(EXIT_ERROR);
                    }
                    for (n, c) in &pages {
                        if let Err(e) = std::fs::write(d.join(n), c) {
                            eprintln!("termira: {n}: {e}");
                            return ExitCode::from(EXIT_ERROR);
                        }
                    }
                    println!("wrote {} man pages to {}", pages.len(), d.display());
                    ExitCode::SUCCESS
                }
                None => {
                    out(&pages[0].1);
                    ExitCode::SUCCESS
                }
            };
        }
        None => {}
    }
    // macOS: an app opened from the Finder or the Dock runs in `/`; its shells start in the home directory, as in Terminal.app.
    #[cfg(target_os = "macos")]
    if std::env::current_dir().is_ok_and(|d| d == std::path::Path::new("/"))
        && let Some(home) = std::env::var_os("HOME")
    {
        let _ = std::env::set_current_dir(home);
    }
    let cfg = match load_config(&cli) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("termira: {e}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let socket = cli.socket.clone().unwrap_or_else(|| termira_config::runtime_socket(&cfg.general));
    if let Some(code) = forward_to_running(&cli, &cfg, &socket) {
        return code;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(m) = display_libs::missing() {
        eprintln!("termira: {m}");
        return ExitCode::from(EXIT_ERROR);
    }
    // Make sure panes started by us use the same socket when `msg` runs inside them.
    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("termira: cannot connect to the display server: {e}");
            return ExitCode::from(EXIT_ERROR);
        }
    };
    let proxy = event_loop.create_proxy();
    let path = config_path(&cli);
    let _server = if cli.no_ipc {
        None
    } else {
        let p = proxy.clone();
        match ipc_server::Server::start(socket.clone(), move |req| {
            let (tx, rx) = mpsc::channel();
            p.send_event(UserEvent::Ipc(req, tx)).ok()?;
            Some(rx)
        }) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("termira: remote control disabled: {e}");
                None
            }
        }
    };
    if cfg.general.watch_config {
        watch_config(path.clone(), proxy.clone());
    }
    let rules = Config::load_with_rules(&path).map(|(_, r)| r).unwrap_or_default();
    let mut app = App::new(cli, proxy, cfg, path);
    app.auto_rules = rules;
    let mut app = handler::multi::Multi::new(app);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("termira: {e}");
        return ExitCode::from(EXIT_ERROR);
    }
    ExitCode::SUCCESS
}
