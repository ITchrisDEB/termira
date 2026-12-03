//! Help text (`-h` short, `--help` long) and the usage line.

use crate::model::{Arg, Command, Kind};

/// Line width: `$COLUMNS` clamped to 40..=100, 100 by default.
pub fn term_width() -> usize {
    std::env::var("COLUMNS").ok().and_then(|c| c.parse::<usize>().ok()).unwrap_or(100).clamp(40, 100)
}

/// Split `text` into lines of at most `width` columns (words longer than that stay whole).
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for w in para.split_whitespace() {
            let len = line.chars().count();
            if len > 0 && len + 1 + w.chars().count() > width {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(w);
        }
        out.push(line);
    }
    out
}

/// Argument help with its extras: `[env: X] [default: y] [possible values: a, b]`.
pub fn arg_help(a: &Arg) -> String {
    let mut s = a.help.to_string();
    let mut add = |t: String| {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str(&t);
    };
    if let Some(e) = a.env {
        add(format!("[env: {e}]"));
    }
    if let Some(d) = a.default {
        add(format!("[default: {d}]"));
    }
    if !a.possible.is_empty() {
        let n: Vec<_> = a.possible.iter().map(|p| p.name).collect();
        add(format!("[possible values: {}]", n.join(", ")));
    }
    s
}

/// Usage line(s), without the `Usage: ` prefix.
pub fn usage(cmd: &Command, path: &str) -> String {
    let mut base = path.to_string();
    if cmd.args.iter().any(|a| !a.is_positional() && !a.hidden) {
        base.push_str(" [OPTIONS]");
    }
    for a in cmd.positionals() {
        base.push(' ');
        base.push_str(&a.display());
    }
    if let Some(l) = cmd.last_arg() {
        base.push_str(&format!(" [-- <{}>...]", l.label()));
    }
    let has_subs = cmd.visible_subs().next().is_some();
    if !has_subs {
        return base;
    }
    if cmd.args_conflict_with_subs {
        format!("{base}\n       {path} <COMMAND>")
    } else if cmd.subcommand_required {
        format!("{base} <COMMAND>")
    } else {
        format!("{base} [COMMAND]")
    }
}

/// A two-column section: `(title, [(label, text)])`.
type Section = (String, Vec<(String, String)>);

fn push_section(out: &mut String, sec: &Section, width: usize) {
    if sec.1.is_empty() {
        return;
    }
    out.push_str(&format!("\n{}:\n", sec.0));
    let left = sec.1.iter().map(|(l, _)| l.chars().count()).filter(|n| *n <= 40).max().unwrap_or(0);
    let col = 2 + left + 2;
    for (spec, text) in &sec.1 {
        let n = spec.chars().count();
        if n > 40 {
            out.push_str(&format!("  {spec}\n"));
            for l in wrap(text, width.saturating_sub(col)) {
                out.push_str(&format!("{:col$}{l}\n", ""));
            }
            continue;
        }
        let lines = wrap(text, width.saturating_sub(col).max(20));
        out.push_str(format!("  {spec:<left$}  {}", lines[0]).trim_end());
        out.push('\n');
        for l in &lines[1..] {
            out.push_str(&format!("{:col$}{l}\n", ""));
        }
    }
}

/// Full help for a command. `path` is the full command line
/// (`termira msg split`), `inherited` the parents' global options.
pub fn render(cmd: &Command, path: &str, inherited: &[&Arg], long: bool) -> String {
    let width = term_width();
    let mut out = String::new();
    let about = if long { cmd.long_about.unwrap_or(cmd.about) } else { cmd.about };
    if !about.is_empty() {
        for l in wrap(about, width) {
            out.push_str(&l);
            out.push('\n');
        }
    }
    out.push_str(&format!("\nUsage: {}\n", usage(cmd, path)));

    let subs: Vec<(String, String)> = cmd
        .visible_subs()
        .map(|s| {
            let mut t = s.about.to_string();
            if !s.visible_aliases.is_empty() {
                let label = if s.visible_aliases.len() > 1 { "aliases" } else { "alias" };
                t.push_str(&format!(" [{label}: {}]", s.visible_aliases.join(", ")));
            }
            (s.name.to_string(), t)
        })
        .collect();
    push_section(&mut out, &("Commands".into(), subs), width);

    let mut pos: Vec<(String, String)> =
        cmd.args.iter().filter(|a| a.is_positional() && !a.hidden).map(|a| (a.display(), arg_help(a))).collect();
    for p in &mut pos {
        p.1 = p.1.trim().to_string();
    }
    push_section(&mut out, &("Arguments".into(), pos), width);

    let mut sections: Vec<Section> = vec![("Options".into(), Vec::new())];
    let opts = cmd.args.iter().chain(inherited.iter().copied()).filter(|a| !a.is_positional() && !a.hidden);
    for a in opts {
        let title = a.heading.unwrap_or("Options");
        let idx = match sections.iter().position(|s| s.0 == title) {
            Some(i) => i,
            None => {
                sections.push((title.to_string(), Vec::new()));
                sections.len() - 1
            }
        };
        sections[idx].1.push((a.display(), arg_help(a)));
    }
    let help_text = match (long, cmd.long_about.is_some()) {
        (false, true) => "Print help (see more with '--help')",
        (true, true) => "Print help (see a summary with '-h')",
        _ => "Print help",
    };
    sections[0].1.push(("-h, --help".into(), help_text.into()));
    if cmd.version.is_some() {
        sections[0].1.push(("-V, --version".into(), "Print version".into()));
    }
    for s in &sections {
        push_section(&mut out, s, width);
    }
    if let Some(a) = cmd.after_help {
        out.push('\n');
        out.push_str(a);
        out.push('\n');
    }
    out
}

/// Text of `--version`: `termira-msg 0.1.0`.
pub fn version_text(cmd: &Command, path: &str) -> String {
    format!("{} {}\n", path.replace(' ', "-"), cmd.version.unwrap_or(""))
}

/// True when parsing must read a value for the argument.
pub fn wants_value(a: &Arg) -> bool {
    matches!(a.kind, Kind::Value | Kind::Rest)
}
