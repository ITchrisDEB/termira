//! Development tools written in Rust (no shell or Python script in the repository).
//!
//! Usage: `cargo run -p xtask -- <command>`
//!   check-vendored    checks the headers of vendored files and VENDORED.md
//!   options           regenerates docs/OPTIONS.md (every setting, from the schema)
//!   plugin-api        regenerates docs/PLUGIN_API.md (events and host functions of the script plugins)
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
        Some("plugin-api") => {
            let path = root.join("docs").join("PLUGIN_API.md");
            match std::fs::write(&path, termira_plugin::api_markdown()) {
                Ok(()) => {
                    println!("wrote {}", path.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{}: {e}", path.display());
                    ExitCode::FAILURE
                }
            }
        }
        Some("man") => install::regenerate_docs(&root),
        Some("install") => install::install(&root, args.next().unwrap_or("/usr/local")),
        Some("shot") => shot::run(&root, &all[1..]),
        Some("shot-inner") => shot::inner(&root, &all[1..]),
        _ => {
            eprintln!("usage: cargo run -p xtask -- check-vendored | options | plugin-api | man | install [PREFIX] | shot PREFIX ...");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    /// The packaging recipes name the version themselves: they must follow `Cargo.toml` (a stale `pkgver` makes
    /// the Arch package download another version's sources).
    #[test]
    fn packaging_versions_follow_the_workspace() {
        let root = crate::vendored::workspace_root();
        let cargo = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let version = cargo.lines().find_map(|l| l.strip_prefix("version = \"")).and_then(|v| v.strip_suffix('"')).expect("workspace version");
        for (file, needle) in [
            ("packaging/arch/PKGBUILD", format!("pkgver={version}\n")),
            ("packaging/arch/.SRCINFO", format!("pkgver = {version}\n")),
            ("packaging/arch/git/PKGBUILD", format!("pkgver={version}.r0")),
            ("packaging/arch/git/.SRCINFO", format!("pkgver = {version}.r0")),
            ("packaging/rpm/termira.spec", format!("%{{!?pkgver:{version}}}")),
            ("packaging/rpm/termira.spec", format!("- {version}-1\n")),
            ("packaging/homebrew/termira.rb", format!("/v{version}.tar.gz")),
        ] {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            assert!(text.contains(&needle), "{file} does not name version {version} (`{needle}`)");
        }
    }
}
