//! Parse an argument list from the description of a [`Command`].

use crate::error::{Error, ErrorKind};
use crate::help;
use crate::matches::{Entry, Matches, Source};
use crate::model::{Arg, Command, Kind};
use crate::suggest;

/// Parse `argv` (without the program name).
pub fn parse(root: &Command, argv: &[String]) -> Result<Matches, Error> {
    let mut path = vec![root.name];
    level(root, &mut path, &[], argv)
}

/// A recognised option: a declared argument, or the built-in help / version flags.
enum Found<'a> {
    Arg(&'a Arg),
    Help(bool),
    Version,
}

struct Level<'a, 'b> {
    cmd: &'a Command,
    here: String,
    inherited: &'b [&'a Arg],
    usage: String,
}

impl<'a> Level<'a, '_> {
    fn known(&self) -> impl Iterator<Item = &'a Arg> + '_ {
        self.cmd.args.iter().chain(self.inherited.iter().copied())
    }
    fn err(&self, kind: ErrorKind, msg: &str, tip: Option<String>) -> Error {
        Error::usage(kind, msg, tip, &self.usage)
    }
    fn find_long(&self, name: &str) -> Option<Found<'a>> {
        match name {
            "help" => return Some(Found::Help(true)),
            "version" if self.cmd.version.is_some() => return Some(Found::Version),
            _ => {}
        }
        self.known().find(|a| !a.is_positional() && (a.long == Some(name) || a.aliases.contains(&name))).map(Found::Arg)
    }
    fn find_short(&self, c: char) -> Option<Found<'a>> {
        match c {
            'h' => return Some(Found::Help(false)),
            'V' if self.cmd.version.is_some() => return Some(Found::Version),
            _ => {}
        }
        self.known().find(|a| !a.is_positional() && a.short == Some(c)).map(Found::Arg)
    }
    fn help(&self, long: bool, kind: ErrorKind) -> Error {
        Error::new(kind, help::render(self.cmd, &self.here, self.inherited, long))
    }
    fn unknown_long(&self, name: &str, raw: &str) -> Error {
        let mut cands: Vec<&str> = vec!["help"];
        if self.cmd.version.is_some() {
            cands.push("version");
        }
        for a in self.known().filter(|a| !a.hidden) {
            cands.extend(a.long);
        }
        let tip = match suggest::best(name, cands) {
            Some(s) => Some(format!("did you mean '--{s}'?")),
            None if self.cmd.last_arg().is_some() => Some(format!("to pass '{raw}' as a value, use '-- {raw}'")),
            None => None,
        };
        self.err(ErrorKind::UnknownArgument, &format!("unexpected argument '{raw}' found"), tip)
    }
    fn invalid(&self, a: &Arg, v: &str, why: Option<String>) -> Error {
        let mut msg = format!("invalid value '{v}' for '{}'", a.error_name());
        let mut tip = None;
        if let Some(w) = why {
            msg.push_str(&format!(": {w}"));
        } else {
            let names: Vec<&str> = a.possible.iter().map(|p| p.name).collect();
            msg.push_str(&format!("\n  [possible values: {}]", names.join(", ")));
            tip = suggest::best(v, names).map(|s| format!("did you mean '{s}'?"));
        }
        self.err(ErrorKind::InvalidValue, &msg, tip)
    }
    fn check_value(&self, a: &Arg, v: &str) -> Result<(), Error> {
        if !a.possible.is_empty() && !a.possible.iter().any(|p| p.name == v) {
            return Err(self.invalid(a, v, None));
        }
        if let Some(f) = a.validator {
            f(v).map_err(|e| self.invalid(a, v, Some(e)))?;
        }
        Ok(())
    }
    fn store(&self, m: &mut Matches, a: &'a Arg, v: Option<String>, source: Source) -> Result<(), Error> {
        for o in &a.overrides {
            m.remove(o);
        }
        if let Some(v) = &v {
            self.check_value(a, v)?;
        }
        if matches!(a.kind, Kind::Value | Kind::Optional) {
            m.remove(a.id);
        }
        let e = m.entry_mut(a.id, source);
        e.source = source;
        e.occurrences += 1;
        e.values.extend(v);
        Ok(())
    }
    fn missing_value(&self, a: &Arg) -> Error {
        self.err(
            ErrorKind::MissingValue,
            &format!("a value is required for '{}' but none was supplied", a.error_name()),
            None,
        )
    }
}

fn is_hyphenated(s: &str) -> bool {
    s.len() > 1 && s.starts_with('-')
}

/// Apply a recognised option; `inline` is the attached value (`--x=v`, `-xv`).
fn apply<'a>(
    lv: &Level<'a, '_>,
    m: &mut Matches,
    a: &'a Arg,
    inline: Option<String>,
    argv: &[String],
    i: &mut usize,
    raw: &str,
) -> Result<(), Error> {
    match a.kind {
        Kind::Flag | Kind::Count => {
            if let Some(v) = inline {
                let msg = format!("unexpected value '{v}' for '{raw}' found; no more were expected");
                return Err(lv.err(ErrorKind::UnknownArgument, &msg, None));
            }
            lv.store(m, a, None, Source::Cli)
        }
        Kind::Value => {
            let v = match inline {
                Some(v) => v,
                None => match argv.get(*i) {
                    Some(n) if a.allow_hyphen || !is_hyphenated(n) => {
                        *i += 1;
                        n.clone()
                    }
                    _ => return Err(lv.missing_value(a)),
                },
            };
            lv.store(m, a, Some(v), Source::Cli)
        }
        Kind::Optional => {
            let v = match inline {
                Some(v) => v,
                None => match argv.get(*i) {
                    Some(n) if !is_hyphenated(n) => {
                        *i += 1;
                        n.clone()
                    }
                    _ => a.default_missing.unwrap_or("").to_string(),
                },
            };
            lv.store(m, a, Some(v), Source::Cli)
        }
        Kind::Rest => {
            let mut vals: Vec<String> = inline.into_iter().collect();
            vals.extend_from_slice(&argv[(*i).min(argv.len())..]);
            *i = argv.len();
            if vals.is_empty() {
                return Err(lv.missing_value(a));
            }
            for v in vals {
                lv.store(m, a, Some(v), Source::Cli)?;
            }
            Ok(())
        }
        Kind::Positional | Kind::Last => unreachable!("a positional has no option name"),
    }
}

fn level<'a>(cmd: &'a Command, path: &mut Vec<&'static str>, inherited: &[&'a Arg], argv: &[String]) -> Result<Matches, Error> {
    let here = path.join(" ");
    let lv = Level { cmd, usage: help::usage(cmd, &here), here, inherited };
    let mut m = Matches::new(cmd.name);
    if argv.is_empty() && cmd.arg_required_else_help {
        return Err(lv.help(false, ErrorKind::DisplayHelpOnMissing));
    }
    let mut down: Vec<&'a Arg> = inherited.to_vec();
    down.extend(cmd.args.iter().filter(|a| a.global));
    let positionals: Vec<&Arg> = cmd.positionals().collect();
    let mut next_pos = 0;
    let (mut i, mut after_dd) = (0, false);

    while i < argv.len() {
        let t = argv[i].as_str();
        i += 1;
        if !after_dd && t == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && t.starts_with("--") {
            let (name, inline) = match t[2..].split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (&t[2..], None),
            };
            match lv.find_long(name) {
                Some(Found::Help(long)) => return Err(lv.help(long, ErrorKind::DisplayHelp)),
                Some(Found::Version) => return Err(Error::new(ErrorKind::DisplayVersion, help::version_text(cmd, &lv.here))),
                Some(Found::Arg(a)) => apply(&lv, &mut m, a, inline, argv, &mut i, &format!("--{name}"))?,
                None => return Err(lv.unknown_long(name, &format!("--{name}"))),
            }
            continue;
        }
        if !after_dd && is_hyphenated(t) {
            let chars: Vec<char> = t[1..].chars().collect();
            let mut k = 0;
            while k < chars.len() {
                let c = chars[k];
                k += 1;
                match lv.find_short(c) {
                    Some(Found::Help(long)) => return Err(lv.help(long, ErrorKind::DisplayHelp)),
                    Some(Found::Version) => {
                        return Err(Error::new(ErrorKind::DisplayVersion, help::version_text(cmd, &lv.here)))
                    }
                    Some(Found::Arg(a)) if a.takes_value() => {
                        let rest: String = chars[k..].iter().collect();
                        let inline = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(&rest).to_string());
                        apply(&lv, &mut m, a, inline, argv, &mut i, &format!("-{c}"))?;
                        break;
                    }
                    Some(Found::Arg(a)) => apply(&lv, &mut m, a, None, argv, &mut i, &format!("-{c}"))?,
                    None => {
                        return Err(lv.err(ErrorKind::UnknownArgument, &format!("unexpected argument '-{c}' found"), None))
                    }
                }
            }
            continue;
        }
        // Subcommand or positional argument.
        if !after_dd && next_pos == 0 {
            if let Some(sub) = cmd.find_sub(t) {
                if cmd.args_conflict_with_subs {
                    let clash = cmd.args.iter().find(|a| !a.global && m.is_present(a.id));
                    if let Some(a) = clash {
                        let msg = format!("the argument '{}' cannot be used with the subcommand '{}'", a.error_name(), sub.name);
                        return Err(lv.err(ErrorKind::Conflict, &msg, None));
                    }
                }
                path.push(sub.name);
                let child = level(sub, path, &down, &argv[i..])?;
                path.pop();
                for g in &down {
                    if let Some(e) = child.entry(g.id).filter(|e| e.source == Source::Cli) {
                        m.put(g.id, e.clone());
                    }
                }
                m.set_sub(child);
                break;
            }
        }
        if let Some(a) = positionals.get(next_pos) {
            next_pos += 1;
            lv.store(&mut m, a, Some(t.to_string()), Source::Cli)?;
        } else if let (Some(a), true) = (cmd.last_arg(), after_dd) {
            lv.store(&mut m, a, Some(t.to_string()), Source::Cli)?;
        } else if cmd.visible_subs().next().is_some() && !after_dd {
            let names = cmd.visible_subs().flat_map(|s| std::iter::once(s.name).chain(s.visible_aliases.iter().copied()));
            let tip = suggest::best(t, names).map(|s| format!("did you mean '{s}'?"));
            return Err(lv.err(ErrorKind::UnknownSubcommand, &format!("unrecognized subcommand '{t}'"), tip));
        } else {
            let tip = cmd.last_arg().map(|_| format!("to pass '{t}' as a value, use '-- {t}'"));
            return Err(lv.err(ErrorKind::UnknownArgument, &format!("unexpected argument '{t}' found"), tip));
        }
    }
    finish(&lv, &mut m, &down)?;
    Ok(m)
}

/// Environment variables, default values, required arguments, and conflicts.
fn finish<'a>(lv: &Level<'a, '_>, m: &mut Matches, _down: &[&'a Arg]) -> Result<(), Error> {
    let cmd = lv.cmd;
    for a in &cmd.args {
        if m.is_present(a.id) {
            continue;
        }
        if let Some(v) = a.env.and_then(|e| std::env::var(e).ok()).filter(|v| !v.is_empty()) {
            lv.store(m, a, Some(v), Source::Env)?;
        } else if let Some(d) = a.default {
            m.put(a.id, Entry { values: vec![d.to_string()], occurrences: 1, source: Source::Default });
        }
    }
    let missing: Vec<String> =
        cmd.args.iter().filter(|a| (a.required) && !m.is_present(a.id)).map(|a| a.error_name()).collect();
    if !missing.is_empty() {
        let msg = format!("the following required arguments were not provided:\n  {}", missing.join("\n  "));
        return Err(lv.err(ErrorKind::MissingRequired, &msg, None));
    }
    for a in cmd.args.iter().filter(|a| m.is_explicit(a.id)) {
        for c in &a.conflicts {
            if let Some(b) = cmd.find_arg(c).filter(|b| m.is_explicit(b.id)) {
                let msg = format!("the argument '{}' cannot be used with '{}'", a.error_name(), b.error_name());
                return Err(lv.err(ErrorKind::Conflict, &msg, None));
            }
        }
    }
    if cmd.subcommand_required && m.subcommand().is_none() {
        let names: Vec<&str> = cmd.visible_subs().map(|s| s.name).collect();
        let msg = format!("'{}' requires a subcommand but one was not provided\n  [subcommands: {}]", lv.here, names.join(", "));
        return Err(lv.err(ErrorKind::SubcommandRequired, &msg, None));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Command {
        Command::new("prog")
            .version("1.0")
            .arg(Arg::new("max").short('m').long("maximise").help("max"))
            .arg(Arg::new("title").short('T').long("title").value())
            .arg(Arg::new("dbg").short('d').long("debug").count())
            .arg(Arg::new("exec").short('x').long("execute").rest())
            .arg(Arg::new("imp").long("import").optional().default_missing(""))
            .arg(Arg::new("mode").long("mode").value().choices(&["a", "bb"]))
            .arg(Arg::new("r").long("restore").overrides(&["nr"]))
            .arg(Arg::new("nr").long("no-restore").overrides(&["r"]))
            .arg(Arg::new("p").long("pane").value().conflicts(&["all"]))
            .arg(Arg::new("all").long("all"))
            .arg(Arg::new("tail").last())
            .subcommand(
                Command::new("sub")
                    .arg(Arg::new("t").long("timeout").value().default("5").global())
                    .arg(Arg::new("name").positional().required())
                    .subcommand(Command::new("inner").alias("in")),
            )
            .args_conflict_with_subcommands()
            .build()
    }

    fn run(a: &[&str]) -> Result<Matches, Error> {
        parse(&sample(), &a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn flags_and_values() {
        let m = run(&["-m", "-T", "Hi", "--title=Yo", "-ddd"]).unwrap();
        assert!(m.flag("max"));
        assert_eq!(m.get("title"), Some("Yo"));
        assert_eq!(m.count("dbg"), 3);
        assert_eq!(run(&["-THi"]).unwrap().get("title"), Some("Hi"));
    }

    #[test]
    fn rest_and_trailing() {
        let m = run(&["-x", "ls", "-la"]).unwrap();
        assert_eq!(m.values("exec"), ["ls", "-la"]);
        let m = run(&["--", "vim", "f"]).unwrap();
        assert_eq!(m.values("tail"), ["vim", "f"]);
    }

    #[test]
    fn optional_value() {
        assert_eq!(run(&["--import"]).unwrap().get("imp"), Some(""));
        assert_eq!(run(&["--import", "x"]).unwrap().get("imp"), Some("x"));
    }

    #[test]
    fn suggestion_for_typo() {
        let e = run(&["--maximize"]).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::UnknownArgument);
        assert!(e.to_string().contains("did you mean '--maximise'?"), "{e}");
        let e = run(&["--mode", "b"]).unwrap_err();
        assert!(e.to_string().contains("possible values: a, bb"), "{e}");
        let e = run(&["sbu"]).unwrap_err();
        assert!(e.to_string().contains("did you mean 'sub'?"), "{e}");
    }

    #[test]
    fn conflicts_and_overrides() {
        assert_eq!(run(&["--pane", "1", "--all"]).unwrap_err().kind(), ErrorKind::Conflict);
        let m = run(&["--restore", "--no-restore"]).unwrap();
        assert!(!m.flag("r") && m.flag("nr"));
    }

    #[test]
    fn subcommands_and_globals() {
        let m = run(&["sub", "n", "--timeout", "9"]).unwrap();
        let (n, s) = m.subcommand().unwrap();
        assert_eq!((n, s.get("name")), ("sub", Some("n")));
        assert_eq!(s.get("t"), Some("9"));
        let m = run(&["sub", "--timeout", "3", "n", "inner"]).unwrap_err();
        assert_eq!(m.kind(), ErrorKind::UnknownSubcommand);
        assert_eq!(run(&["sub", "n"]).unwrap().subcommand().unwrap().1.get("t"), Some("5"));
        assert_eq!(run(&["-m", "sub", "n"]).unwrap_err().kind(), ErrorKind::Conflict);
        assert_eq!(run(&["sub"]).unwrap_err().kind(), ErrorKind::MissingRequired);
    }

    #[test]
    fn help_and_version() {
        let e = run(&["--help"]).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::DisplayHelp);
        assert!(e.to_string().contains("Usage: prog"));
        assert!(run(&["-V"]).unwrap_err().to_string().starts_with("prog 1.0"));
        assert_eq!(run(&["--title"]).unwrap_err().kind(), ErrorKind::MissingValue);
    }

    #[test]
    fn definition_is_consistent() {
        sample().debug_assert();
    }
}
