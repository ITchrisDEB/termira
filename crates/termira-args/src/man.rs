//! Generate a roff manual page (man(7)) for a command.
//!
//! Sections produced, in order: NAME, SYNOPSIS, DESCRIPTION, OPTIONS, one section per
//! option heading (WINDOW, TERMINALS...), SUBCOMMANDS, text added by the caller, VERSION.

use std::fmt::Write as _;

use crate::model::{Arg, Command, Kind};

/// Turn `` `code` `` spans of already escaped text into bold (`\fBcode\fR`), as man pages do for literals.
/// An odd number of backticks is left untouched. Not for the NAME line (`whatis` parsers want plain text).
pub fn bold_code(escaped: &str) -> String {
    if escaped.matches('`').count() % 2 == 1 {
        return escaped.to_string();
    }
    let mut out = String::with_capacity(escaped.len() + 16);
    let mut open = false;
    for c in escaped.chars() {
        if c == '`' {
            out.push_str(if open { "\\fR" } else { "\\fB" });
            open = !open;
        } else {
            out.push(c);
        }
    }
    out
}

/// Escape text for roff, code spans in bold: `\`, `-`, `'`, and lines that start with `.` or `'`.
pub fn escape(s: &str) -> String {
    bold_code(&escape_plain(s))
}

/// Escape text for roff without any markup (NAME line).
pub fn escape_plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (n, line) in s.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        if line.starts_with('.') || line.starts_with('\'') {
            out.push_str("\\&");
        }
        for c in line.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '-' => out.push_str("\\-"),
                '\'' => out.push_str("\\*(Aq"),
                c => out.push(c),
            }
        }
    }
    out
}

pub struct ManPage<'a> {
    cmd: &'a Command,
    path: Vec<&'static str>,
    inherited: Vec<&'a Arg>,
    title: Option<String>,
    section: &'a str,
    date: &'a str,
    manual: &'a str,
    before_version: String,
    after_version: String,
}

impl<'a> ManPage<'a> {
    /// `path`: command path (`["termira", "msg"]`); `inherited`: the parents'
    /// global options, which also apply here.
    pub fn new(cmd: &'a Command, path: &[&'static str], inherited: &[&'a Arg]) -> Self {
        ManPage {
            cmd,
            path: path.to_vec(),
            inherited: inherited.to_vec(),
            title: None,
            section: "1",
            date: "",
            manual: "User Commands",
            before_version: String::new(),
            after_version: String::new(),
        }
    }
    /// Title of the `.TH` header (by default the path joined with hyphens).
    pub fn title(mut self, t: &str) -> Self {
        self.title = Some(t.to_string());
        self
    }
    pub fn section(mut self, s: &'a str) -> Self {
        self.section = s;
        self
    }
    pub fn date(mut self, d: &'a str) -> Self {
        self.date = d;
        self
    }
    pub fn manual(mut self, m: &'a str) -> Self {
        self.manual = m;
        self
    }
    /// Roff inserted between SUBCOMMANDS and VERSION.
    pub fn before_version(mut self, s: String) -> Self {
        self.before_version = s;
        self
    }
    /// Roff inserted after VERSION.
    pub fn after_version(mut self, s: String) -> Self {
        self.after_version = s;
        self
    }

    fn dashed(&self) -> String {
        self.path.join("-")
    }

    fn tag(a: &Arg) -> String {
        if a.is_positional() {
            let l = a.label();
            return if a.kind == Kind::Positional && a.required { format!("<\\fI{l}\\fR>") } else { format!("[\\fI{l}\\fR]") };
        }
        let mut t = match (a.short, a.long) {
            (Some(c), Some(l)) => format!("\\fB\\-{c}\\fR, \\fB\\-\\-{}\\fR", escape(l)),
            (Some(c), None) => format!("\\fB\\-{c}\\fR"),
            (None, Some(l)) => format!("\\fB\\-\\-{}\\fR", escape(l)),
            (None, None) => String::new(),
        };
        if a.takes_value() {
            let v = escape(&a.value_display());
            if a.kind == Kind::Optional {
                let _ = write!(t, " [\\fI<{}>\\fR]", escape(&a.label()));
            } else {
                let _ = write!(t, " \\fI{v}\\fR");
            }
        }
        if let Some(d) = a.default {
            let _ = write!(t, " [default: {}]", escape(d));
        }
        t
    }

    fn entry(out: &mut String, a: &Arg) {
        let mut help = a.help.to_string();
        if let Some(e) = a.env {
            let _ = write!(help, " [env: {e}]");
        }
        let _ = writeln!(out, ".TP\n{}\n{}", Self::tag(a), escape(&help));
        if !a.possible.is_empty() {
            out.push_str(".br\n\\fIPossible values:\\fR\n.RS 14\n");
            for p in &a.possible {
                match p.help {
                    Some(h) => {
                        let _ = writeln!(out, ".IP \\(bu 2\n{}: {}", escape(p.name), escape(h));
                    }
                    None => {
                        let _ = writeln!(out, ".IP \\(bu 2\n{}", escape(p.name));
                    }
                }
            }
            out.push_str(".RE\n");
        }
    }

    fn synopsis(&self) -> String {
        let mut s = format!("\\fB{}\\fR", escape(&self.path.join(" ")));
        let opts = self.cmd.args.iter().chain(self.inherited.iter().copied()).filter(|a| !a.is_positional() && !a.hidden);
        for a in opts {
            let dots = if a.kind == Kind::Count { "..." } else { "" };
            match (a.short, a.long) {
                (Some(c), Some(l)) => {
                    let _ = write!(s, " [\\fB\\-{c}\\fR|\\fB\\-\\-{}\\fR]{dots}", escape(l));
                }
                (Some(c), None) => {
                    let _ = write!(s, " [\\fB\\-{c}\\fR]{dots}");
                }
                (None, Some(l)) => {
                    let _ = write!(s, " [\\fB\\-\\-{}\\fR]{dots}", escape(l));
                }
                _ => {}
            }
        }
        s.push_str(" [\\fB\\-h\\fR|\\fB\\-\\-help\\fR]");
        if self.cmd.version.is_some() {
            s.push_str(" [\\fB\\-V\\fR|\\fB\\-\\-version\\fR]");
        }
        for a in self.cmd.positionals() {
            let _ = write!(s, " {}", Self::tag(a));
        }
        if let Some(l) = self.cmd.last_arg() {
            let _ = write!(s, " [\\fI{}\\fR]", escape(&l.label()));
        }
        if self.cmd.visible_subs().next().is_some() {
            s.push_str(if self.cmd.subcommand_required { " <\\fIsubcommands\\fR>" } else { " [\\fIsubcommands\\fR]" });
        }
        s
    }

    pub fn render(&self) -> String {
        let cmd = self.cmd;
        let mut o = String::from(".ie \\n(.g .ds Aq \\(aq\n.el .ds Aq '\n");
        let title = self.title.clone().unwrap_or_else(|| self.dashed().to_uppercase());
        let _ = writeln!(
            o,
            ".TH {title} {} \"{}\" \"{} {}\" \"{}\"",
            self.section,
            self.date,
            self.dashed(),
            cmd.version.unwrap_or(""),
            self.manual
        );
        let _ = writeln!(o, ".SH NAME\n{} \\- {}", escape_plain(&self.dashed()), escape_plain(cmd.about).replace('`', ""));
        let _ = writeln!(o, ".SH SYNOPSIS\n{}", self.synopsis());
        let desc = cmd.long_about.unwrap_or(cmd.about);
        if !desc.is_empty() {
            let _ = writeln!(o, ".SH DESCRIPTION\n{}", escape(desc));
        }

        // OPTIONS: options with no heading, inherited globals, help and version, then positionals.
        o.push_str(".SH OPTIONS\n");
        let all = || cmd.args.iter().chain(self.inherited.iter().copied()).filter(|a| !a.is_positional() && !a.hidden);
        for a in all().filter(|a| a.heading.is_none()) {
            Self::entry(&mut o, a);
        }
        o.push_str(&format!(".TP\n\\fB\\-h\\fR, \\fB\\-\\-help\\fR\nPrint help{}\n", if cmd.long_about.is_some() { " (see a summary with \\*(Aq\\-h\\*(Aq)" } else { "" }));
        if cmd.version.is_some() {
            o.push_str(".TP\n\\fB\\-V\\fR, \\fB\\-\\-version\\fR\nPrint version\n");
        }
        for a in cmd.args.iter().filter(|a| a.is_positional() && !a.hidden) {
            Self::entry(&mut o, a);
        }
        let mut headings: Vec<&str> = Vec::new();
        for h in all().filter_map(|a| a.heading) {
            if !headings.contains(&h) {
                headings.push(h);
            }
        }
        for h in headings {
            let _ = writeln!(o, ".SH {}", escape(&h.to_uppercase()));
            for a in all().filter(|a| a.heading == Some(h)) {
                Self::entry(&mut o, a);
            }
        }
        if cmd.visible_subs().next().is_some() {
            o.push_str(".SH SUBCOMMANDS\n");
            for s in cmd.visible_subs() {
                let name = format!("{}-{}", self.dashed(), s.name);
                let _ = writeln!(o, ".TP\n{}({})\n{}", escape(&name), self.section, escape(s.about));
            }
        }
        o.push_str(&self.before_version);
        if let Some(v) = cmd.version {
            let _ = writeln!(o, ".SH VERSION\nv{v}");
        }
        o.push_str(&self.after_version);
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping() {
        assert_eq!(escape("a-b\\c"), "a\\-b\\\\c");
        assert_eq!(escape(".x"), "\\&.x");
        assert_eq!(escape("it's"), "it\\*(Aqs");
    }

    #[test]
    fn page_has_sections() {
        let c = Command::new("p")
            .about("Does things")
            .version("1.2")
            .arg(Arg::new("a").short('a').long("all-things").help("All").heading("Group"))
            .arg(Arg::new("n").positional().required().help("Name"))
            .subcommand(Command::new("s").about("Sub"))
            .build();
        let p = ManPage::new(&c, &["p"], &[]).title("P").date("now").render();
        for needle in [".TH P 1", ".SH NAME", ".SH SYNOPSIS", ".SH OPTIONS", ".SH GROUP", ".SH SUBCOMMANDS", "p\\-s(1)", ".SH VERSION", "\\-\\-all\\-things"] {
            assert!(p.contains(needle), "{needle} absent de\n{p}");
        }
    }
}
