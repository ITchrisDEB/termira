//! Automatic profiles and overrides: `[[auto_profile]]` rules.
//!
//! ```toml
//! [[auto_profile]]
//! name     = "prod"
//! host     = ["prod-*.example.com", "10.0.{1,2}.*"]
//! profile  = "prod"            # chosen profile
//! priority = 10
//! [auto_profile.override]      # profile fields applied on top
//! opacity = 0.9
//! ```
//!
//! Criteria (all optional, at least one required): `host`, `user`, `cwd`, `command`. Each
//! accepts a string or a list (OR between patterns); a pattern prefixed with `!` excludes.
//! Criteria of the same rule combine with AND.
//!
//! Patterns: simple globs (`*`, `?`, `[a-z]`, `[!x]`, `{a,b}`). For `cwd`, `*` does not cross
//! `/` and `**` does. Regular expressions are not supported: this crate
//! has no dependency on `termira-term::minire`.
//!
//! Resolution ([`resolve_profile`]): among the rules that match, the rule with the highest
//! `priority` (on a tie, the first in the file) that sets `profile` chooses the base
//! profile; the `override`s of ALL matching rules are then applied by increasing
//! priority (the highest wins).

use termira_toml::{DecodeError, FromToml, TableReader, ToToml, Value};

use crate::{Config, Profile};

/// One or more patterns.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Patterns(pub Vec<String>);

impl FromToml for Patterns {
    /// Accept a string or a list of strings.
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        match v {
            Value::String(s) => Ok(Patterns(vec![s.clone()])),
            Value::Array(_) => Vec::<String>::from_toml(v).map(Patterns),
            other => Err(DecodeError::expected("a string or a list of strings", other)),
        }
    }
    fn from_missing() -> Option<Self> {
        Some(Patterns::default())
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutoProfile {
    pub name: Option<String>,
    pub profile: Option<String>,
    pub host: Patterns,
    pub user: Patterns,
    pub cwd: Patterns,
    pub command: Patterns,
    pub priority: i32,
    /// TOML key `override` (a reserved word in Rust).
    pub overrides: Option<termira_toml::Table>,
}

impl FromToml for AutoProfile {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        let mut r = TableReader::new(v)?;
        let name = r.field_or::<Option<String>>("name", None)?;
        let profile = r.field_or::<Option<String>>("profile", None)?;
        let host = r.field_or("host", Patterns::default())?;
        let user = r.field_or("user", Patterns::default())?;
        let cwd = r.field_or("cwd", Patterns::default())?;
        let command = r.field_or("command", Patterns::default())?;
        let priority = r.field_or::<i32>("priority", 0)?;
        let overrides = match r.raw("override") {
            None => None,
            Some(Value::Table(t)) => Some(t.clone()),
            Some(other) => return Err(DecodeError::expected("a table", other).in_key("override")),
        };
        r.finish()?;
        Ok(AutoProfile { name, profile, host, user, cwd, command, priority, overrides })
    }
}

impl AutoProfile {
    pub fn label(&self, index: usize) -> String {
        self.name.clone().unwrap_or_else(|| format!("#{}", index + 1))
    }
}

/// Read the value of `auto_profile` (an array of tables).
pub fn parse_rules(v: &Value) -> Result<Vec<AutoProfile>, String> {
    Vec::<AutoProfile>::from_toml(v).map_err(|e| e.to_string())
}

/// Context of a terminal to classify.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Context {
    pub host: Option<String>,
    pub user: Option<String>,
    pub cwd: Option<String>,
    /// Command line of the foreground process.
    pub command: Option<String>,
    /// Home directory, used to expand `~` in `cwd` patterns.
    pub home: Option<String>,
}

impl Context {
    /// Deduce host and user from an `ssh [options] [user@]host [command]` line.
    pub fn from_command_line(line: &str) -> Context {
        let mut c = Context { command: Some(line.trim().to_string()), ..Default::default() };
        let words = split_words(line);
        let prog = words.first().map(|w| w.rsplit('/').next().unwrap_or(w).to_string());
        if prog.as_deref() == Some("ssh") {
            if let Some((u, h)) = ssh_target(&words[1..]) {
                c.user = u;
                c.host = Some(h);
            }
        }
        c
    }
}

fn split_words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for ch in line.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"') | (None, '\'') => {
                quote = Some(ch);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `ssh` options that consume the next argument.
const SSH_ARG_OPTS: &[char] = &['B', 'b', 'c', 'D', 'E', 'e', 'F', 'I', 'i', 'J', 'L', 'l', 'm', 'O', 'o', 'p', 'Q', 'R', 'S', 'W', 'w'];

fn ssh_target(args: &[String]) -> Option<(Option<String>, String)> {
    let mut user_opt: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            i += 1;
            break;
        }
        if let Some(rest) = a.strip_prefix('-') {
            if rest.is_empty() {
                return None;
            }
            // Clustered `-vv`, `-p22`, `-lroot`: look at the option that takes a value.
            let mut chars = rest.chars();
            let mut consumed_next = false;
            while let Some(ch) = chars.next() {
                if SSH_ARG_OPTS.contains(&ch) {
                    let attached: String = chars.collect();
                    let val = if attached.is_empty() {
                        consumed_next = true;
                        args.get(i + 1).cloned().unwrap_or_default()
                    } else {
                        attached
                    };
                    if ch == 'l' {
                        user_opt = Some(val);
                    }
                    break;
                }
            }
            i += if consumed_next { 2 } else { 1 };
            continue;
        }
        break;
    }
    let target = args.get(i)?;
    let (user, host) = match target.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_string()), h.to_string()),
        None => (user_opt, target.clone()),
    };
    // `ssh://user@host:port`
    let host = host.strip_prefix("ssh://").unwrap_or(&host).to_string();
    let host = if host.starts_with('[') { host.trim_start_matches('[').split(']').next().unwrap_or("").to_string() } else { host };
    if host.is_empty() {
        None
    } else {
        Some((user, host))
    }
}

// ---------------------------------------------------------------------------
// Glob
// ---------------------------------------------------------------------------

/// Expand `{a,b}` alternatives (nesting allowed, 256 variants maximum).
fn expand_braces(p: &str) -> Result<Vec<String>, String> {
    let chars: Vec<char> = p.chars().collect();
    let mut depth = 0;
    let mut start = None;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' => {
                // A character class hides the braces.
                let mut j = i + 1;
                while j < chars.len() && chars[j] != ']' {
                    j += 1;
                }
                i = j;
            }
            '{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' => {
                if depth == 0 {
                    return Err(format!("unbalanced `}}` in `{p}`"));
                }
                depth -= 1;
                if depth == 0 {
                    let s = start.unwrap();
                    let inner: String = chars[s + 1..i].iter().collect();
                    let (pre, post): (String, String) = (chars[..s].iter().collect(), chars[i + 1..].iter().collect());
                    let mut alts = Vec::new();
                    let (mut d, mut cur) = (0, String::new());
                    for c in inner.chars() {
                        match c {
                            '{' => {
                                d += 1;
                                cur.push(c);
                            }
                            '}' => {
                                d -= 1;
                                cur.push(c);
                            }
                            ',' if d == 0 => alts.push(std::mem::take(&mut cur)),
                            c => cur.push(c),
                        }
                    }
                    alts.push(cur);
                    let mut out = Vec::new();
                    for a in alts {
                        out.extend(expand_braces(&format!("{pre}{a}{post}"))?);
                        if out.len() > 256 {
                            return Err(format!("too many alternatives in `{p}`"));
                        }
                    }
                    return Ok(out);
                }
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return Err(format!("unclosed `{{` in `{p}`"));
    }
    Ok(vec![p.to_string()])
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Text,
    Path,
}

/// Compiled pattern element.
enum Tok {
    Lit(char),
    One,
    /// Character class: (set, negation).
    Class(Vec<(char, char)>, bool),
    /// `*` (crosses `/` when `true`).
    Star(bool),
}

fn compile(pat: &[char], mode: Mode) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pat.len() {
        match pat[i] {
            '*' => {
                let double = pat.get(i + 1) == Some(&'*');
                out.push(Tok::Star(double || mode == Mode::Text));
                i += if double { 2 } else { 1 };
                continue;
            }
            '?' => out.push(Tok::One),
            '[' => {
                let end = pat.iter().skip(i + 2).position(|c| *c == ']').map(|p| p + i + 2)?;
                let mut set = &pat[i + 1..end];
                let neg = matches!(set.first(), Some('!') | Some('^'));
                if neg {
                    set = &set[1..];
                }
                let mut ranges = Vec::new();
                let mut k = 0;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == '-' {
                        ranges.push((set[k], set[k + 2]));
                        k += 3;
                    } else {
                        ranges.push((set[k], set[k]));
                        k += 1;
                    }
                }
                out.push(Tok::Class(ranges, neg));
                i = end;
            }
            '\\' if i + 1 < pat.len() => {
                out.push(Tok::Lit(pat[i + 1]));
                i += 1;
            }
            c => out.push(Tok::Lit(c)),
        }
        i += 1;
    }
    Some(out)
}

/// Match by backtracking on the last star: O(n·m), with no exponential blow-up.
fn glob_match(pat: &[char], s: &[char], mode: Mode) -> bool {
    let Some(toks) = compile(pat, mode) else { return false };
    let one = |t: &Tok, c: char| -> bool {
        match t {
            Tok::Lit(l) => *l == c,
            Tok::One => !(mode == Mode::Path && c == '/'),
            Tok::Class(r, neg) => r.iter().any(|(a, b)| *a <= c && c <= *b) != *neg,
            Tok::Star(_) => false,
        }
    };
    let (mut p, mut i) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None; // (token position, position in s)
    while i < s.len() {
        if p < toks.len() && matches!(toks[p], Tok::Star(_)) {
            star = Some((p, i));
            p += 1;
        } else if p < toks.len() && one(&toks[p], s[i]) {
            p += 1;
            i += 1;
        } else if let Some((sp, si)) = star {
            let Tok::Star(crosses) = toks[sp] else { return false };
            if !crosses && s[si] == '/' {
                return false;
            }
            star = Some((sp, si + 1));
            p = sp + 1;
            i = si + 1;
        } else {
            return false;
        }
    }
    while p < toks.len() && matches!(toks[p], Tok::Star(_)) {
        p += 1;
    }
    p == toks.len()
}


/// Check the syntax of a pattern.
pub fn check_pattern(p: &str) -> Result<(), String> {
    let p = p.strip_prefix('!').unwrap_or(p);
    if p.is_empty() {
        return Err("empty pattern".into());
    }
    for alt in expand_braces(p)? {
        let mut open = false;
        for c in alt.chars() {
            match c {
                '[' if !open => open = true,
                ']' => open = false,
                _ => {}
            }
        }
        if open {
            return Err(format!("unclosed `[` in `{p}`"));
        }
    }
    Ok(())
}

/// Does a pattern (with braces) match `s`?
pub fn glob(pattern: &str, s: &str, path: bool, ignore_case: bool) -> bool {
    let Ok(alts) = expand_braces(pattern) else { return false };
    let mode = if path { Mode::Path } else { Mode::Text };
    let fold = |t: &str| -> Vec<char> { if ignore_case { t.to_lowercase().chars().collect() } else { t.chars().collect() } };
    let sc = fold(s);
    alts.iter().any(|a| glob_match(&fold(a), &sc, mode))
}

/// Criterion: at least one positive pattern matches and no `!` pattern matches.
/// An empty list constrains nothing (`None`).
fn criterion(pats: &Patterns, value: Option<&str>, path: bool, ic: bool, home: Option<&str>) -> Option<bool> {
    if pats.0.is_empty() {
        return None;
    }
    let Some(v) = value else { return Some(false) };
    let expand = |p: &str| -> String {
        match (path, home, p.strip_prefix('~')) {
            (true, Some(h), Some(rest)) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", h.trim_end_matches('/')),
            _ => p.to_string(),
        }
    };
    let mut pos = false;
    let mut any_pos = false;
    for p in &pats.0 {
        if let Some(n) = p.strip_prefix('!') {
            if glob(&expand(n), v, path, ic) {
                return Some(false);
            }
        } else {
            any_pos = true;
            pos |= glob(&expand(p), v, path, ic);
        }
    }
    Some(if any_pos { pos } else { true })
}

impl AutoProfile {
    pub fn matches(&self, ctx: &Context) -> bool {
        let home = ctx.home.as_deref();
        let parts = [
            criterion(&self.host, ctx.host.as_deref(), false, true, home),
            criterion(&self.user, ctx.user.as_deref(), false, false, home),
            criterion(&self.cwd, ctx.cwd.as_deref(), true, false, home),
            criterion(&self.command, ctx.command.as_deref(), false, false, home),
        ];
        let mut constrained = false;
        for p in parts.into_iter().flatten() {
            constrained = true;
            if !p {
                return false;
            }
        }
        constrained
    }
}

/// Matching rules, from highest priority to lowest.
pub fn matching<'a>(rules: &'a [AutoProfile], ctx: &Context) -> Vec<(usize, &'a AutoProfile)> {
    let mut v: Vec<(usize, &AutoProfile)> = rules.iter().enumerate().filter(|(_, r)| r.matches(ctx)).collect();
    v.sort_by(|a, b| b.1.priority.cmp(&a.1.priority).then(a.0.cmp(&b.0)));
    v
}

/// First winning rule (profile + priority), or `None`.
pub fn resolve<'a>(rules: &'a [AutoProfile], ctx: &Context) -> Option<&'a AutoProfile> {
    matching(rules, ctx).into_iter().next().map(|(_, r)| r)
}

/// Resolved profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    /// Name of the base profile used.
    pub profile_name: String,
    pub profile: Profile,
    /// Labels of the matching rules, from highest priority to lowest.
    pub matched: Vec<String>,
}

fn merge(base: &mut termira_toml::Table, over: &termira_toml::Table) {
    for (k, v) in over {
        match (base.get_mut(k), v) {
            (Some(termira_toml::Value::Table(b)), termira_toml::Value::Table(o)) => merge(b, o),
            _ => {
                base.insert(k, v.clone());
            }
        }
    }
}

/// Apply the rules to a context. `base`: requested profile (otherwise `default_profile`).
pub fn resolve_profile(cfg: &Config, rules: &[AutoProfile], ctx: &Context, base: Option<&str>) -> Result<Resolved, String> {
    let hits = matching(rules, ctx);
    let chosen = hits.iter().find_map(|(_, r)| r.profile.clone());
    let name = chosen.or_else(|| base.map(str::to_string)).unwrap_or_else(|| cfg.default_profile.clone());
    let prof = cfg.profiles.get(&name).ok_or_else(|| format!("profile `{name}` does not exist"))?;
    let mut table = match prof.to_toml() {
        Value::Table(t) => t,
        _ => return Err("profile is not a table".into()),
    };
    // Increasing priority: the highest is applied last.
    for (i, r) in hits.iter().rev() {
        if let Some(o) = &r.overrides {
            merge(&mut table, o);
        }
        let _ = i;
    }
    let profile = Profile::from_toml(&Value::Table(table)).map_err(|e| format!("override: {e}"))?;
    let matched = hits.iter().map(|(i, r)| r.label(*i)).collect();
    Ok(Resolved { profile_name: name, profile, matched })
}

/// Validate a configuration's rules: patterns, criteria, profiles, overrides.
pub fn validate_rules(cfg: &Config, rules: &[AutoProfile]) -> Result<(), String> {
    for (i, r) in rules.iter().enumerate() {
        let l = r.label(i);
        if r.host.0.is_empty() && r.user.0.is_empty() && r.cwd.0.is_empty() && r.command.0.is_empty() {
            return Err(format!("auto_profile {l}: needs at least one of host, user, cwd, command"));
        }
        for (what, p) in [("host", &r.host), ("user", &r.user), ("cwd", &r.cwd), ("command", &r.command)] {
            for pat in &p.0 {
                check_pattern(pat).map_err(|e| format!("auto_profile {l}: {what}: {e}"))?;
            }
        }
        if r.profile.is_none() && r.overrides.is_none() {
            return Err(format!("auto_profile {l}: needs `profile` or `override`"));
        }
        if let Some(p) = &r.profile {
            if !cfg.profiles.contains_key(p) {
                return Err(format!("auto_profile {l}: profile `{p}` is not defined"));
            }
        }
        if let Some(o) = &r.overrides {
            // Overrides must be valid profile fields.
            let mut base = match Profile::default().to_toml() {
                Value::Table(t) => t,
                _ => unreachable!(),
            };
            merge(&mut base, o);
            let p = Profile::from_toml(&Value::Table(base)).map_err(|e| format!("auto_profile {l}: override: {e}"))?;
            let mut tmp = cfg.clone();
            tmp.profiles.insert("__check".into(), p);
            tmp.validate().map_err(|e| format!("auto_profile {l}: override: {e}"))?;
        }
    }
    Ok(())
}
