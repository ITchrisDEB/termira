//! `termira-mcp`: MCP server on stdio for a running termira.
//!
//! Usage: `termira-mcp --socket PATH --policy FILE [--audit FILE] [--prompt-marker TEXT]`
//! Without `--policy`, everything is denied. Confirmations are requested on /dev/tty.

use std::io::{stdin, stdout};
use std::path::PathBuf;
use std::process::ExitCode;

use termira_api::{audit::Audit, confirm, Client, Executor, McpServer, Policy};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("termira-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let (mut socket, mut policy, mut audit, mut marker) = (None, None, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} expects a value"));
        match a.as_str() {
            "--socket" => socket = Some(PathBuf::from(value("--socket")?)),
            "--policy" => policy = Some(PathBuf::from(value("--policy")?)),
            "--audit" => audit = Some(PathBuf::from(value("--audit")?)),
            "--prompt-marker" => marker = Some(value("--prompt-marker")?),
            "-h" | "--help" => {
                println!("usage: termira-mcp --socket PATH --policy FILE [--audit FILE] [--prompt-marker TEXT]");
                return Ok(());
            }
            other => return Err(format!("unknown option \"{other}\"")),
        }
    }
    let socket = socket.ok_or("--socket is required")?;
    let policy = match policy {
        Some(p) => Policy::load(&p)?,
        None => Policy::deny_all(),
    };
    let audit = match audit {
        Some(p) => Audit::to_file(&p).map_err(|e| format!("audit log {}: {e}", p.display()))?,
        None => Audit::disabled(),
    };
    let mut client = Client::new(socket);
    if let Some(m) = marker {
        client = client.with_prompt_marker(m);
    }
    let exec = Executor::new(Box::new(client), policy, audit, confirm::tty_confirmer());
    McpServer::new(exec).serve(stdin().lock(), stdout().lock()).map_err(|e| e.to_string())
}
