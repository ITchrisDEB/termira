//! Shell completions generated from the command description: bash, zsh, fish and elvish.

mod bash;
mod elvish;
mod fish;
mod zsh;

use crate::model::{Arg, Command, Kind};
use crate::traits::Shell;

/// Generate the completion script of `shell` for `cmd`, invoked as `name` in the shell.
pub fn generate(shell: Shell, cmd: &Command, name: &str) -> String {
    match shell {
        Shell::Bash => bash::generate(cmd, name),
        Shell::Zsh => zsh::generate(cmd, name),
        Shell::Fish => fish::generate(cmd, name),
        Shell::Elvish => elvish::generate(cmd, name),
    }
}

/// One command in the tree, with the path that reaches it and the inherited global options.
pub(crate) struct Node<'a> {
    /// Successive names, including the root; may contain aliases.
    pub names: Vec<&'static str>,
    pub cmd: &'a Command,
    pub inherited: Vec<&'a Arg>,
}

impl<'a> Node<'a> {
    /// Visible options: own options, then inherited globals.
    pub fn options(&self) -> Vec<&'a Arg> {
        self.cmd.args.iter().chain(self.inherited.iter().copied()).filter(|a| !a.is_positional() && !a.hidden).collect()
    }
    /// Names and help of the visible subcommands, aliases included.
    pub fn subs(&self) -> Vec<(&'static str, &'static str)> {
        let mut v = Vec::new();
        for s in self.cmd.visible_subs() {
            v.push((s.name, s.about));
            for a in &s.visible_aliases {
                v.push((*a, s.about));
            }
        }
        v
    }
    /// Allowed values of the first positional argument, when it has any.
    pub fn positional_values(&self) -> Vec<&'static str> {
        self.cmd.positionals().next().map(|a| a.possible.iter().map(|p| p.name).collect()).unwrap_or_default()
    }
}

/// Every node, one per combination of names and aliases (`msg` and `remote`).
pub(crate) fn nodes(root: &Command) -> Vec<Node<'_>> {
    fn rec<'a>(c: &'a Command, names: &mut Vec<&'static str>, inh: &[&'a Arg], out: &mut Vec<Node<'a>>) {
        out.push(Node { names: names.clone(), cmd: c, inherited: inh.to_vec() });
        let mut down = inh.to_vec();
        down.extend(c.args.iter().filter(|a| a.global));
        for s in c.subs.iter().filter(|s| !s.hidden) {
            let all = std::iter::once(&s.name).chain(&s.aliases).chain(&s.visible_aliases);
            for n in all {
                names.push(n);
                rec(s, names, &down, out);
                names.pop();
            }
        }
    }
    let mut out = Vec::new();
    rec(root, &mut vec![root.name], &[], &mut out);
    out
}

/// One node per command (without the alias variants).
pub(crate) fn primary_nodes(root: &Command) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    root.walk(&mut |path, c, inh| out.push(Node { names: path.to_vec(), cmd: c, inherited: inh.to_vec() }));
    out
}

/// Identifier usable in a shell function name.
pub(crate) fn ident(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Wrap in POSIX single quotes.
pub(crate) fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// True for an option that expects a value.
pub(crate) fn takes_value(a: &Arg) -> bool {
    matches!(a.kind, Kind::Value | Kind::Optional | Kind::Rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PossibleValue;

    fn sample() -> Command {
        Command::new("prog")
            .arg(Arg::new("m").short('m').long("maximise").help("Max it"))
            .arg(Arg::new("t").short('t').long("title").value().help("Title"))
            .arg(Arg::new("mode").long("mode").value().possible(vec![PossibleValue::new("a").help("A"), PossibleValue::new("b")]))
            .arg(Arg::new("f").long("file").value().hint(crate::ValueHint::File))
            .subcommand(
                Command::new("sub")
                    .visible_alias("s")
                    .about("A sub")
                    .arg(Arg::new("g").long("global").value().global())
                    .subcommand(Command::new("leaf").about("Leaf"))
                    .subcommand(Command::new("shell").arg(Arg::new("shell").positional().required().values_of::<Shell>())),
            )
            .build()
    }

    #[test]
    fn every_shell_mentions_options_and_subs() {
        let c = sample();
        for s in <Shell as crate::ValueEnum>::variants() {
            let out = generate(*s, &c, "prog");
            for needle in ["maximise", "title", "sub", "leaf", "mode"] {
                assert!(out.contains(needle), "{s:?}: {needle} absent");
            }
        }
    }

    #[test]
    fn aliases_get_their_own_node() {
        let c = sample();
        assert!(nodes(&c).iter().any(|n| n.names == ["prog", "s", "leaf"]));
        assert_eq!(primary_nodes(&c).len(), 4);
    }
}
