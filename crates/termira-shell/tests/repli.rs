//! Shells without integration (dash, sh, ksh, tcsh, cmd, unknown): a clean fallback, changing nothing, with an explicit message.
//! These tests do not need the shells to be installed: only the program name is examined.

use std::ffi::OsString;
use termira_shell::{prepare, Injection};

fn os(s: &str) -> OsString {
    OsString::from(s)
}

#[test]
fn chaque_shell_sans_integration_se_replie_avec_un_message() {
    for (path, name) in [
        ("/usr/bin/dash", "dash"),
        ("/bin/sh", "sh"),
        ("/usr/bin/ksh", "ksh"),
        ("/usr/bin/mksh", "ksh"),
        ("/usr/bin/tcsh", "tcsh"),
        ("/bin/csh", "tcsh"),
        ("/opt/exotique/monshell", "inconnu"),
    ] {
        let args = vec![os("-i")];
        let env = vec![(os("HOME"), os("/tmp"))];
        let plan = prepare(std::ffi::OsStr::new(path), &args, &env);
        let Injection::Unsupported(m) = &plan.injection else { panic!("{path} : {:?}", plan.injection) };
        assert!(m.contains("shell integration disabled"), "{path}: {m}");
        assert!(m.contains("OSC 133") && m.contains("bash, zsh, fish"), "{path}: the message says what to use: {m}");
        assert!(m.contains(name) || name == "inconnu", "{path}: the message names the shell: {m}");
        // Nothing is modified: same arguments, no added variable, no temporary file.
        assert_eq!(plan.argv.last().map(|a| a.to_string_lossy().into_owned()), Some("-i".to_string()), "{path}");
        assert!(plan.env.iter().all(|(k, _)| k != "ZDOTDIR" && k != "BASH_ENV" && k != "ENV" && k != "XDG_DATA_DIRS"), "{path} : {:?}", plan.env);
        assert!(plan.cleanup.is_empty(), "{path}");
        assert_eq!(plan.notice(), Some(m.as_str()));
    }
}
