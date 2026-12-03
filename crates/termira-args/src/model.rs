//! Declarative description of commands and arguments.

/// Callback of [`Command::walk`]: path, command, inherited global options.
pub type WalkFn<'a, 'b> = dyn FnMut(&[&'static str], &'a Command, &[&'a Arg]) + 'b;

/// Value check, called before the argument is accepted.
pub type Validator = fn(&str) -> Result<(), String>;

/// An allowed value, with optional help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PossibleValue {
    pub name: &'static str,
    pub help: Option<&'static str>,
}

impl PossibleValue {
    pub fn new(name: &'static str) -> Self {
        PossibleValue { name, help: None }
    }
    pub fn help(mut self, help: &'static str) -> Self {
        self.help = Some(help);
        self
    }
}

/// Shape of an argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Boolean option (`--quake`).
    Flag,
    /// Repeatable option that counts its occurrences (`-dd`).
    Count,
    /// Option with exactly one value (`--title X`).
    Value,
    /// Option with an optional value (`--session [FILE]`).
    Optional,
    /// Option that consumes the rest of the line, hyphens included (`-x CMD ARG...`).
    Rest,
    /// Single positional argument.
    Positional,
    /// Positional arguments placed after `--`.
    Last,
}

/// Completion hint for the value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueHint {
    #[default]
    Any,
    File,
    Dir,
    Command,
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub id: &'static str,
    pub short: Option<char>,
    pub long: Option<&'static str>,
    pub aliases: Vec<&'static str>,
    pub value_name: Option<&'static str>,
    pub help: &'static str,
    pub heading: Option<&'static str>,
    pub kind: Kind,
    pub possible: Vec<PossibleValue>,
    pub default: Option<&'static str>,
    pub default_missing: Option<&'static str>,
    pub env: Option<&'static str>,
    pub conflicts: Vec<&'static str>,
    pub overrides: Vec<&'static str>,
    pub global: bool,
    pub required: bool,
    pub hidden: bool,
    pub hint: ValueHint,
    pub validator: Option<Validator>,
    pub allow_hyphen: bool,
}

impl Arg {
    pub fn new(id: &'static str) -> Self {
        Arg {
            id,
            short: None,
            long: None,
            aliases: Vec::new(),
            value_name: None,
            help: "",
            heading: None,
            kind: Kind::Flag,
            possible: Vec::new(),
            default: None,
            default_missing: None,
            env: None,
            conflicts: Vec::new(),
            overrides: Vec::new(),
            global: false,
            required: false,
            hidden: false,
            hint: ValueHint::Any,
            validator: None,
            allow_hyphen: false,
        }
    }
    pub fn short(mut self, c: char) -> Self {
        self.short = Some(c);
        self
    }
    pub fn long(mut self, l: &'static str) -> Self {
        self.long = Some(l);
        self
    }
    /// Extra long name that is accepted but not shown.
    pub fn alias(mut self, l: &'static str) -> Self {
        self.aliases.push(l);
        self
    }
    pub fn value_name(mut self, n: &'static str) -> Self {
        self.value_name = Some(n);
        self
    }
    pub fn help(mut self, h: &'static str) -> Self {
        self.help = h;
        self
    }
    pub fn heading(mut self, h: &'static str) -> Self {
        self.heading = Some(h);
        self
    }
    pub fn kind(mut self, k: Kind) -> Self {
        self.kind = k;
        self
    }
    pub fn count(self) -> Self {
        self.kind(Kind::Count)
    }
    pub fn value(self) -> Self {
        self.kind(Kind::Value)
    }
    pub fn optional(self) -> Self {
        self.kind(Kind::Optional)
    }
    pub fn rest(mut self) -> Self {
        self.allow_hyphen = true;
        self.kind(Kind::Rest)
    }
    pub fn positional(self) -> Self {
        self.kind(Kind::Positional)
    }
    pub fn last(self) -> Self {
        self.kind(Kind::Last)
    }
    pub fn possible(mut self, v: Vec<PossibleValue>) -> Self {
        self.possible = v;
        self
    }
    /// Allowed values taken from an enumeration.
    pub fn values_of<E: crate::ValueEnum>(self) -> Self {
        let v = E::variants()
            .iter()
            .map(|e| {
                let p = PossibleValue::new(e.name());
                match e.help() {
                    Some(h) => p.help(h),
                    None => p,
                }
            })
            .collect();
        self.possible(v)
    }
    /// Allowed values without help text.
    pub fn choices(self, names: &[&'static str]) -> Self {
        self.possible(names.iter().map(|n| PossibleValue::new(n)).collect())
    }
    pub fn default(mut self, d: &'static str) -> Self {
        self.default = Some(d);
        self
    }
    /// Value used when the option is given without a value (`Kind::Optional`).
    pub fn default_missing(mut self, d: &'static str) -> Self {
        self.default_missing = Some(d);
        self
    }
    pub fn env(mut self, e: &'static str) -> Self {
        self.env = Some(e);
        self
    }
    pub fn conflicts(mut self, ids: &[&'static str]) -> Self {
        self.conflicts.extend_from_slice(ids);
        self
    }
    /// When this argument is given, the earlier `ids` are forgotten (the last one wins).
    pub fn overrides(mut self, ids: &[&'static str]) -> Self {
        self.overrides.extend_from_slice(ids);
        self
    }
    pub fn global(mut self) -> Self {
        self.global = true;
        self
    }
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
    pub fn hint(mut self, h: ValueHint) -> Self {
        self.hint = h;
        self
    }
    pub fn validate(mut self, v: Validator) -> Self {
        self.validator = Some(v);
        self
    }
    pub fn allow_hyphen(mut self) -> Self {
        self.allow_hyphen = true;
        self
    }

    pub fn is_positional(&self) -> bool {
        matches!(self.kind, Kind::Positional | Kind::Last)
    }
    pub fn takes_value(&self) -> bool {
        matches!(self.kind, Kind::Value | Kind::Optional | Kind::Rest)
    }
    /// Value name: `value_name`, or the identifier in uppercase.
    pub fn label(&self) -> String {
        match self.value_name {
            Some(n) => n.to_string(),
            None => self.id.to_uppercase().replace('_', "-"),
        }
    }
    /// How the value appears in help: `<NAME>`, `[<NAME>]`, `<NAME>...`.
    pub fn value_display(&self) -> String {
        match self.kind {
            Kind::Optional => format!("[<{}>]", self.label()),
            Kind::Rest => format!("<{}>...", self.label()),
            _ => format!("<{}>", self.label()),
        }
    }
    /// Form shown in the argument's help: `-x, --execute <CMD>...` or `<NAME>`.
    pub fn display(&self) -> String {
        if self.is_positional() {
            return match (self.kind, self.required) {
                (Kind::Last, _) => format!("[{}]...", self.label()),
                (_, true) => format!("<{}>", self.label()),
                (_, false) => format!("[{}]", self.label()),
            };
        }
        let mut s = String::new();
        match (self.short, self.long) {
            (Some(c), Some(l)) => s.push_str(&format!("-{c}, --{l}")),
            (Some(c), None) => s.push_str(&format!("-{c}")),
            (None, Some(l)) => s.push_str(&format!("    --{l}")),
            (None, None) => {}
        }
        if self.takes_value() {
            s.push(' ');
            s.push_str(&self.value_display());
        }
        if self.kind == Kind::Count {
            s.push_str("...");
        }
        s
    }
    /// Short name used in error messages: `--title <TITLE>`, `-d`, `<NAME>`.
    pub fn error_name(&self) -> String {
        if self.is_positional() {
            return format!("<{}>", self.label());
        }
        let base = match (self.long, self.short) {
            (Some(l), _) => format!("--{l}"),
            (None, Some(c)) => format!("-{c}"),
            _ => self.id.to_string(),
        };
        if self.takes_value() {
            format!("{base} {}", self.value_display())
        } else {
            base
        }
    }
}

#[derive(Clone, Debug)]
pub struct Command {
    pub name: &'static str,
    pub about: &'static str,
    pub long_about: Option<&'static str>,
    pub after_help: Option<&'static str>,
    pub version: Option<&'static str>,
    pub aliases: Vec<&'static str>,
    pub visible_aliases: Vec<&'static str>,
    pub args: Vec<Arg>,
    pub subs: Vec<Command>,
    pub hidden: bool,
    /// Options of this command cannot be combined with a subcommand.
    pub args_conflict_with_subs: bool,
    pub subcommand_required: bool,
    /// With no arguments, show help (exit code 2).
    pub arg_required_else_help: bool,
    /// Subcommands inherit the version.
    pub propagate_version: bool,
}

impl Command {
    pub fn new(name: &'static str) -> Self {
        Command {
            name,
            about: "",
            long_about: None,
            after_help: None,
            version: None,
            aliases: Vec::new(),
            visible_aliases: Vec::new(),
            args: Vec::new(),
            subs: Vec::new(),
            hidden: false,
            args_conflict_with_subs: false,
            subcommand_required: false,
            arg_required_else_help: false,
            propagate_version: false,
        }
    }
    pub fn about(mut self, a: &'static str) -> Self {
        self.about = a;
        self
    }
    pub fn long_about(mut self, a: &'static str) -> Self {
        self.long_about = Some(a);
        self
    }
    pub fn after_help(mut self, a: &'static str) -> Self {
        self.after_help = Some(a);
        self
    }
    pub fn version(mut self, v: &'static str) -> Self {
        self.version = Some(v);
        self
    }
    pub fn alias(mut self, a: &'static str) -> Self {
        self.aliases.push(a);
        self
    }
    pub fn visible_alias(mut self, a: &'static str) -> Self {
        self.visible_aliases.push(a);
        self
    }
    pub fn arg(mut self, a: Arg) -> Self {
        self.args.push(a);
        self
    }
    pub fn args(mut self, a: impl IntoIterator<Item = Arg>) -> Self {
        self.args.extend(a);
        self
    }
    pub fn subcommand(mut self, c: Command) -> Self {
        self.subs.push(c);
        self
    }
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
    pub fn args_conflict_with_subcommands(mut self) -> Self {
        self.args_conflict_with_subs = true;
        self
    }
    pub fn subcommand_required(mut self) -> Self {
        self.subcommand_required = true;
        self
    }
    pub fn arg_required_else_help(mut self) -> Self {
        self.arg_required_else_help = true;
        self
    }
    pub fn propagate_version(mut self) -> Self {
        self.propagate_version = true;
        self
    }

    /// Finish building: propagate the version and check consistency (panics otherwise).
    pub fn build(mut self) -> Self {
        self.propagate();
        self.debug_assert();
        self
    }

    fn propagate(&mut self) {
        let v = self.version;
        let p = self.propagate_version;
        for s in &mut self.subs {
            if p && s.version.is_none() {
                s.version = v;
            }
            s.propagate_version = p;
            s.propagate();
        }
    }

    pub fn find_long(&self, l: &str) -> Option<&Arg> {
        self.args.iter().find(|a| a.long == Some(l) || a.aliases.contains(&l))
    }
    pub fn find_short(&self, c: char) -> Option<&Arg> {
        self.args.iter().find(|a| a.short == Some(c))
    }
    pub fn find_sub(&self, n: &str) -> Option<&Command> {
        self.subs.iter().find(|s| s.name == n || s.aliases.contains(&n) || s.visible_aliases.contains(&n))
    }
    pub fn find_arg(&self, id: &str) -> Option<&Arg> {
        self.args.iter().find(|a| a.id == id)
    }
    pub fn positionals(&self) -> impl Iterator<Item = &Arg> {
        self.args.iter().filter(|a| a.kind == Kind::Positional)
    }
    pub fn last_arg(&self) -> Option<&Arg> {
        self.args.iter().find(|a| a.kind == Kind::Last)
    }
    /// Visible subcommands.
    pub fn visible_subs(&self) -> impl Iterator<Item = &Command> {
        self.subs.iter().filter(|s| !s.hidden)
    }

    /// Walk the command and its visible subcommands. The callback receives the path
    /// (`["termira", "msg"]`), the command, and the inherited global options.
    pub fn walk<'a>(&'a self, f: &mut WalkFn<'a, '_>) {
        fn rec<'a>(c: &'a Command, path: &mut Vec<&'static str>, inh: &mut Vec<&'a Arg>, f: &mut WalkFn<'a, '_>) {
            f(path, c, inh);
            let n = inh.len();
            inh.extend(c.args.iter().filter(|a| a.global));
            for s in c.visible_subs() {
                path.push(s.name);
                rec(s, path, inh, f);
                path.pop();
            }
            inh.truncate(n);
        }
        rec(self, &mut vec![self.name], &mut Vec::new(), f);
    }

    /// Check the definition: unique identifiers and names, valid conflict references.
    /// Panics on inconsistency (call this from a test).
    pub fn debug_assert(&self) {
        let mut ids = Vec::new();
        let mut longs = vec!["help", "version"];
        let mut shorts = vec!['h', 'V'];
        for a in &self.args {
            assert!(!ids.contains(&a.id), "{}: duplicate identifier `{}`", self.name, a.id);
            ids.push(a.id);
            if let Some(l) = a.long {
                assert!(!longs.contains(&l), "{}: duplicate long option --{l}", self.name);
                longs.push(l);
            }
            for l in &a.aliases {
                assert!(!longs.contains(l), "{}: duplicate alias --{l}", self.name);
                longs.push(l);
            }
            if let Some(c) = a.short {
                assert!(!shorts.contains(&c), "{}: duplicate short option -{c}", self.name);
                shorts.push(c);
            }
            assert!(a.is_positional() || a.short.is_some() || a.long.is_some(), "{}: `{}` has no name", self.name, a.id);
        }
        for a in &self.args {
            for c in a.conflicts.iter().chain(&a.overrides) {
                assert!(ids.contains(c), "{}: `{}` refers to unknown `{c}`", self.name, a.id);
            }
        }
        let mut names = Vec::new();
        for s in &self.subs {
            for n in std::iter::once(&s.name).chain(&s.aliases).chain(&s.visible_aliases) {
                assert!(!names.contains(n), "{}: duplicate subcommand `{n}`", self.name);
                names.push(n);
            }
            s.debug_assert();
        }
        assert!(!(self.subs.is_empty() && self.subcommand_required), "{}: a subcommand is required but none is defined", self.name);
    }
}
