//! Sections appended to the main page: examples, key bindings, files, environment.

use std::fmt::Write as _;

use termira_config::keys::{Action, KeyMap};

pub(crate) const DATE: &str = "December 2026";

/// Escape plain text for roff.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for l in s.lines() {
        let mut line = l.replace('\\', "\\\\").replace('-', "\\-");
        if line.starts_with('.') || line.starts_with('\'') {
            line.insert_str(0, "\\&");
        }
        o.push_str(&line);
        o.push('\n');
    }
    termira_args::man::bold_code(&o)
}

pub(crate) fn sh(out: &mut String, title: &str) {
    let _ = writeln!(out, ".SH {}", title);
}

pub(crate) fn tp(out: &mut String, tag: &str, body: &str) {
    let _ = writeln!(out, ".TP\n\\fB{}\\fR\n{}", esc(tag).trim_end(), esc(body).trim_end());
}

pub(crate) fn examples_section() -> String {
    let mut o = String::new();
    sh(&mut o, "EXAMPLES");
    for (cmd, what) in [
        ("termira", "Open a window with the default profile."),
        ("termira -l dev", "Start the layout named dev from the configuration file."),
        ("termira -p root -T Admin", "Use profile root and the window title Admin."),
        ("termira -- htop", "Run htop instead of the shell; the window closes when it exits."),
        ("termira --working-directory /srv -- ls -la", "Run ls in /srv."),
        ("termira config import terminator > ~/.config/termira/config.toml", "Convert an existing Terminator configuration."),
        ("termira msg split vertical --cmd htop", "Split the focused pane of the running instance."),
        ("termira msg send-text --in-group web -n 'systemctl status nginx'", "Type a command in every pane of group web and press Enter."),
        ("termira msg get-text --pane 3 --lines 50", "Print the last 50 lines of pane 3."),
        ("termira config validate", "Validate the configuration; exit status 2 on error."),
    ] {
        let _ = writeln!(o, ".TP\n\\fB{}\\fR\n{}", esc(cmd).trim_end(), esc(what).trim_end());
    }
    o
}

pub(crate) fn keybindings_section() -> String {
    let km = KeyMap::defaults();
    let mut o = String::new();
    sh(&mut o, "DEFAULT KEY BINDINGS");
    o.push_str("All bindings can be changed in the \\fB[keybindings]\\fR table of the configuration file; several chords may be bound to one action.\n");
    for a in Action::ALL {
        let ch = km.chords_for(*a);
        if ch.is_empty() {
            continue;
        }
        tp(&mut o, &ch.join(", "), &format!("{} ({})", a.doc(), a.name()));
    }
    tp(&mut o, "alt+1 .. alt+9", "Switch to tab N (goto-tab-1 .. goto-tab-9).");
    o
}

pub(crate) fn exit_env_files_bugs() -> String {
    let mut o = String::new();
    sh(&mut o, "EXIT STATUS");
    tp(&mut o, "0", "Success.");
    tp(&mut o, "1", "Runtime error (cannot create the window, cannot reach the running instance, ...).");
    tp(&mut o, "2", "Invalid command line or invalid configuration.");
    tp(&mut o, "3", "A msg command was refused by the running instance (for example unknown pane).");
    sh(&mut o, "ENVIRONMENT");
    tp(&mut o, "TERMIRA_CONFIG", "Configuration file to use (same as --config).");
    tp(&mut o, "TERMIRA_CONFIG_DIR", "Directory that holds config.toml.");
    tp(&mut o, "TERMIRA_SOCKET", "Control socket path (same as --socket).");
    tp(&mut o, "TERMIRA_PANE", "Set in every terminal to the numeric id of its pane; msg commands use it as the default target when run inside a pane.");
    tp(&mut o, "SHELL", "Shell started when the profile does not set one.");
    tp(&mut o, "RUST_LOG", "Fine-grained log filter (overrides -d).");
    tp(&mut o, "NO_COLOR", "Disable coloured output of the information options.");
    sh(&mut o, "FILES");
    tp(&mut o, "~/.config/termira/config.toml", "Main configuration (see termira.toml(5)). Honours $XDG_CONFIG_HOME.");
    tp(&mut o, "~/.local/state/termira/session.toml", "Saved session (tabs, splits, working directories) used by --restore. Honours $XDG_STATE_HOME.");
    tp(&mut o, "$XDG_RUNTIME_DIR/termira.sock", "Control socket used by termira msg.");
    sh(&mut o, "BUGS");
    o.push_str("Report bugs at https://github.com/ITchrisDEB/termira/issues\n");
    o
}

/// SEE ALSO of the main page: the last section, after VERSION.
pub(crate) fn main_see_also() -> String {
    let mut o = String::new();
    sh(&mut o, "SEE ALSO");
    o.push_str("\\fBtermira.toml\\fR(5), \\fBtermira-msg\\fR(1), \\fBterminator\\fR(1)\n");
    o
}
