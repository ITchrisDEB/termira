//! `msg` subcommand: send a control request to a running instance and display the reply.

use std::process::ExitCode;
use std::time::Duration;

use termira_cli::MsgCommand;
use termira_ipc::Response;

use crate::{EXIT_ERROR, EXIT_REFUSED};

/// Splits a script line into words: spaces, single or double quotes, backslash inside double quotes.
pub(crate) fn split_line(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut any = false;
    let mut q: Option<char> = None;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match (q, c) {
            (None, '#') if !any => break,
            (None, '\'' | '"') => {
                q = Some(c);
                any = true;
            }
            (Some(open), c) if c == open => q = None,
            (Some('"'), '\\') => match it.next() {
                Some(n) => cur.push(n),
                None => return Err("backslash at end of line".into()),
            },
            (None, c) if c.is_whitespace() => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (_, c) => {
                cur.push(c);
                any = true;
            }
        }
    }
    if q.is_some() {
        return Err("unclosed quote".into());
    }
    if any {
        out.push(cur);
    }
    Ok(out)
}

/// `msg script FILE`: one `msg` command per line (`#` comment, `sleep SECONDS` to wait), stop at the first error.
/// No script inside a script; the file is limited to 1 MiB.
fn run_script(file: &std::path::Path, socket: Option<&std::path::Path>) -> ExitCode {
    let text = match std::fs::metadata(file).map(|m| m.len()) {
        Ok(n) if n > 1 << 20 => {
            eprintln!("termira: {} exceeds 1 MiB", file.display());
            return ExitCode::from(EXIT_ERROR);
        }
        _ => match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("termira: cannot read {}: {e}", file.display());
                return ExitCode::from(EXIT_ERROR);
            }
        },
    };
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        let words = match split_line(line) {
            Ok(w) if w.is_empty() => continue,
            Ok(w) => w,
            Err(e) => {
                eprintln!("termira: {}:{n}: {e}", file.display());
                return ExitCode::from(EXIT_ERROR);
            }
        };
        if words[0] == "sleep" {
            match words.get(1).and_then(|s| s.parse::<f32>().ok()).filter(|s| (0.0..=3600.0).contains(s)) {
                Some(s) => std::thread::sleep(Duration::from_secs_f32(s)),
                None => {
                    eprintln!("termira: {}:{n}: `sleep` expects a number of seconds (0 to 3600)", file.display());
                    return ExitCode::from(EXIT_ERROR);
                }
            }
            continue;
        }
        if words[0] == "script" {
            eprintln!("termira: {}:{n}: a script cannot launch another script", file.display());
            return ExitCode::from(EXIT_ERROR);
        }
        let mut args: Vec<String> = vec!["termira".into()];
        if let Some(s) = socket {
            args.push("--socket".into());
            args.push(s.display().to_string());
        }
        args.push("msg".into());
        args.extend(words);
        match termira_cli::Cli::try_parse_from(args) {
            Ok(cli) => match cli.subcommand {
                Some(termira_cli::Sub::Msg(mut m)) => {
                    m.socket = cli.socket.clone();
                    let code = msg(m);
                    if code != ExitCode::SUCCESS {
                        eprintln!("termira: {}:{n}: the command failed, script stopped", file.display());
                        return code;
                    }
                }
                _ => {
                    eprintln!("termira: {}:{n}: `msg` command expected", file.display());
                    return ExitCode::from(EXIT_ERROR);
                }
            },
            Err(e) => {
                eprintln!("termira: {}:{n}: {e}", file.display());
                return ExitCode::from(EXIT_ERROR);
            }
        }
    }
    ExitCode::SUCCESS
}

pub(crate) fn msg(m: termira_cli::MsgArgs) -> ExitCode {
    if let MsgCommand::Script { file } = &m.command {
        return run_script(file, m.socket.as_deref());
    }
    let socket = m.socket.clone().unwrap_or_else(|| termira_config::runtime_socket(&termira_config::General::default()));
    let req = m.command.to_request();
    let reply = match termira_ipc::request(&socket, &req, Duration::from_secs(m.timeout)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("termira: no running instance answers on {} ({e})", socket.display());
            return ExitCode::from(EXIT_ERROR);
        }
    };
    match reply {
        Response::Ok => ExitCode::SUCCESS,
        Response::Error { message } => {
            eprintln!("termira: {message}");
            ExitCode::from(EXIT_REFUSED)
        }
        Response::Pong { version } => {
            println!("termira {version}");
            ExitCode::SUCCESS
        }
        Response::Created { id } => {
            println!("{id}");
            ExitCode::SUCCESS
        }
        Response::Text { text } => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Response::Panes { panes } => {
            if matches!(m.command, MsgCommand::List { json: true }) {
                println!("{}", serde_json::to_string_pretty(&panes).unwrap_or_default());
            } else {
                println!("{:>4} {:>3}  {:1} {:>9} {:12} {:20} {:10} {:16} CWD", "ID", "TAB", "F", "SIZE", "GROUP", "TITLE", "PROFILE", "AGENT");
                for p in panes {
                    println!(
                        "{:>4} {:>3}  {:1} {:>9} {:12} {:20} {:10} {:16} {}",
                        p.id,
                        p.tab + 1,
                        if p.focused { "*" } else { "" },
                        format!("{}x{}", p.size.0, p.size.1),
                        p.group.unwrap_or_default(),
                        p.title.chars().take(20).collect::<String>(),
                        if p.rules.is_empty() { p.profile.clone() } else { format!("{}+{}", p.profile, p.rules.join(",")) },
                        p.agent.unwrap_or_default(),
                        p.cwd.unwrap_or_default()
                    );
                }
            }
            ExitCode::SUCCESS
        }
    }
}

#[cfg(test)]
mod tests {
    use super::split_line;

    #[test]
    fn words_quotes_and_comments() {
        assert_eq!(split_line("send-text --enter 'echo a b'").unwrap(), ["send-text", "--enter", "echo a b"]);
        assert_eq!(split_line(r#"set-title "a \"title\"""#).unwrap(), ["set-title", "a \"title\""]);
        assert_eq!(split_line("  split   vertical  ").unwrap(), ["split", "vertical"]);
        assert!(split_line("# nothing here").unwrap().is_empty());
        assert!(split_line("").unwrap().is_empty());
        assert_eq!(split_line("a '' b").unwrap(), ["a", "", "b"], "an empty argument stays an argument");
        assert_eq!(split_line("a#b").unwrap(), ["a#b"], "a # in the middle of a word is not a comment");
    }

    #[test]
    fn broken_lines_are_refused() {
        assert!(split_line("send-text 'not closed").is_err());
        assert!(split_line("x \"a\\").is_err());
    }
}
