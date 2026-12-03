//! Man page and completion generation. Everything is derived from the `termira-args` definition and
//! the configuration defaults so the documentation can never drift from the program.

use termira_args::man::ManPage;
use termira_args::{complete, Shell};

pub use crate::man_sections::esc;
use crate::man_config::config_page;
use crate::man_sections::{examples_section, exit_env_files_bugs, keybindings_section, main_see_also, DATE};
use crate::Cli;

const SEE_ALSO: &str =
    ".SH SEE ALSO\n\\fBtermira\\fR(1), \\fBtermira-msg\\fR(1), \\fBtermira.toml\\fR(5)\n";

/// All pages as `(file name, roff source)`.
pub fn pages() -> Vec<(String, String)> {
    let cmd = Cli::command();
    let mut out = Vec::new();
    cmd.walk(&mut |path, c, inherited| {
        let page = if path.len() == 1 {
            let extra = format!("{}{}{}", keybindings_section(), exit_env_files_bugs(), examples_section());
            ManPage::new(c, path, inherited).title("TERMIRA").date(DATE).before_version(extra).after_version(main_see_also())
        } else {
            ManPage::new(c, path, inherited).date(DATE).after_version(SEE_ALSO.to_string())
        };
        out.push((format!("{}.1", path.join("-")), page.render()));
    });
    out.push(("termira.toml.5".to_string(), config_page()));
    out
}

/// Completion script of `shell` for the whole command line.
pub fn completion(shell: Shell) -> String {
    complete::generate(shell, &Cli::command(), "termira")
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_args::ValueEnum;

    #[test]
    fn pages_are_generated() {
        let p = pages();
        let names: Vec<_> = p.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"termira.1"));
        assert!(names.contains(&"termira-msg.1"));
        assert!(names.contains(&"termira-msg-split.1"));
        assert!(names.contains(&"termira-config-validate.1"));
        assert!(names.contains(&"termira.toml.5"));
        assert!(!names.contains(&"termira-keeper-run.1"));
        for (n, c) in &p {
            assert!(c.starts_with(".TH") || c.contains(".TH"), "{n}");
            assert!(c.len() > 200, "{n}");
        }
    }

    #[test]
    fn main_page_documents_every_flag() {
        let page = &pages()[0].1;
        let cmd = Cli::command();
        for a in &cmd.args {
            if let Some(l) = a.long {
                let needle = l.replace('-', "\\-");
                assert!(page.contains(&needle), "--{l} missing from man page");
            }
        }
        assert!(page.contains("DEFAULT KEY BINDINGS"));
        assert!(page.contains("EXIT STATUS"));
    }

    #[test]
    fn completions_for_all_shells() {
        for s in Shell::variants() {
            let c = completion(*s);
            assert!(c.contains("termira"), "{s:?}");
            assert!(c.contains("maximise") && c.contains("list-keys"), "{s:?}");
        }
    }

    #[test]
    fn escape() {
        assert_eq!(esc("a-b\\c"), "a\\-b\\\\c\n");
        assert!(esc(".x").starts_with("\\&"));
    }
}
