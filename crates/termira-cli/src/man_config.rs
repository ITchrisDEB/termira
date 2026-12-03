//! Manual page `termira.toml(5)`: reference for the configuration file.

use std::fmt::Write as _;

use termira_config::keys::Action;

use crate::man_sections::{esc, sh, tp, DATE};

pub(crate) fn config_page() -> String {
    let mut o = String::new();
    let _ = writeln!(
        o,
        ".TH TERMIRA.TOML 5 \"{DATE}\" \"termira {}\" \"File Formats\"",
        env!("CARGO_PKG_VERSION")
    );
    sh(&mut o, "NAME");
    o.push_str("termira.toml \\- configuration file of termira\n");
    sh(&mut o, "DESCRIPTION");
    o.push_str(&esc(
        "The configuration is a single TOML file. Every key is optional; missing keys take the documented default. \
Unknown keys are errors, so a misspelt option is reported (with its line) instead of silently ignored. \
Use termira config validate to validate and termira config show --effective to print the effective configuration. \
With watch_config enabled the running instance reloads the file when it changes and keeps the old configuration \
if the new file is invalid.",
    ));
    sh(&mut o, "LOCATION");
    o.push_str(&esc(
        "~/.config/termira/config.toml, or the file given by --config or $TERMIRA_CONFIG. \
termira config init writes a commented starter file; termira config import terminator converts a Terminator configuration.",
    ));
    sh(&mut o, "OPTIONS");
    // One entry per setting, generated from the schema descriptor (the same source as `config validate` and the preferences): the page is complete by construction.
    for (cat, keys) in termira_config::schema::by_category() {
        let _ = writeln!(o, ".SS {}", esc(cat.title()).trim_end());
        for k in keys {
            let range = match (k.min, k.max) {
                (Some(a), Some(b)) => format!(", range {a}-{b}"),
                _ => String::new(),
            };
            tp(&mut o, k.path, &format!("{}; default {}{range}. {}", k.kind.name(), k.default.display(), k.description));
        }
    }
    sh(&mut o, "PROFILE DEFAULTS");
    let defaults = toml_default_profile();
    o.push_str(".nf\n");
    o.push_str(&esc(&defaults));
    o.push_str(".fi\n");
    sh(&mut o, "ACTIONS");
    o.push_str("Names usable in [keybindings] and with termira msg action:\n");
    for a in Action::ALL {
        tp(&mut o, &a.name(), a.doc());
    }
    tp(&mut o, "goto-tab-1 .. goto-tab-9", "Switch to tab N.");
    o.push_str(".PP\nWith a parameter, in [keybindings] and [key_tables] only:\n");
    for (name, doc) in [
        ("send:TEXT", "Type text into the terminal (escapes \\n \\t \\e \\xNN)."),
        ("spawn:COMMAND", "Open a new tab running the command."),
        ("run:COMMAND", "Run the command in the background, with no terminal, in the focused pane's context."),
        ("split-right:COMMAND", "Split the focused pane and run the command in the new pane on the right, in the focused pane's directory."),
        ("split-down:COMMAND", "Same, in a new pane below."),
        ("table:NAME", "Enter the key table NAME (modal bindings)."),
        ("pop-table", "Leave the current key table."),
    ] {
        tp(&mut o, name, doc);
    }
    sh(&mut o, "KEY CHORDS");
    o.push_str(&esc(
        "A chord is zero or more modifiers followed by a key, joined with +: ctrl, shift, alt, super. \
Keys are single letters or digits, or one of enter tab escape space backspace delete insert home end pageup pagedown \
up down left right plus minus equal comma period slash backslash semicolon apostrophe grave bracketleft bracketright f1 .. f24. \
Example: ctrl+shift+e.",
    ));
    sh(&mut o, "THEMES");
    o.push_str(&esc(&format!("Built-in: {}.", termira_config::theme::BUILTIN.join(", "))));
    sh(&mut o, "LAYOUT EXAMPLE");
    o.push_str(".nf\n");
    o.push_str(&esc(
        "[layouts.dev]\n[[layouts.dev.tab]]\ntitle = \"dev\"\n[layouts.dev.tab.root]\nsplit = \"vertical\"   # side by side\nratio = 0.6\n\
[[layouts.dev.tab.root.children]]\ncommand = \"nvim\"\nfocus = true\n[[layouts.dev.tab.root.children]]\ncwd = \"~/project\"\ngroup = \"build\"",
    ));
    o.push_str(".fi\n");
    sh(&mut o, "SEE ALSO");
    o.push_str("\\fBtermira\\fR(1), \\fBtermira-msg\\fR(1)\n");
    o
}

fn toml_default_profile() -> String {
    let c = termira_config::Config::default();
    let p = c.profile(None);
    toml_to_string(p)
}

fn toml_to_string(p: &termira_config::Profile) -> String {
    // Only the keys, in a compact form, derived from the real defaults.
    let mut s = String::from("[profiles.default]\n");
    let v = format!("{p:#?}");
    for line in v.lines().skip(1) {
        let l = line.trim().trim_end_matches(',');
        if l == ")" || l == "}" || l.is_empty() {
            continue;
        }
        if let Some((k, val)) = l.split_once(": ") {
            let _ = writeln!(s, "{k} = {val}");
        }
    }
    s
}
