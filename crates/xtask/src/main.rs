//! Development tools written in Rust (no shell or Python script in the repository).
//!
//! Usage: `cargo run -p xtask -- <command>`
//!   check-vendored    checks the headers of vendored files and VENDORED.md
//!   options           regenerates docs/OPTIONS.md (every setting, from the schema)
//!   man               regenerates man/ and completions/ with the release binary
//!   install [PREFIX]  installs the binary, manual, completions, and .desktop (default /usr/local)
//!   shot PREFIX ...   captures of the application in a virtual KWin (see shot.rs), with no real screen

mod install;
mod options;
mod shot;
mod vendored;

use std::process::ExitCode;

fn main() -> ExitCode {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let mut args = all.iter().map(String::as_str);
    let root = vendored::workspace_root();
    match args.next() {
        Some("check-vendored") => vendored::check(&root),
        Some("options") => options::run(&root),
        Some("man") => install::regenerate_docs(&root),
        Some("install") => install::install(&root, args.next().unwrap_or("/usr/local")),
        Some("shot") => shot::run(&root, &all[1..]),
        Some("shot-inner") => shot::inner(&root, &all[1..]),
        _ => {
            eprintln!("usage: cargo run -p xtask -- check-vendored | options | man | install [PREFIX] | shot PREFIX ...");
            ExitCode::from(2)
        }
    }
}
