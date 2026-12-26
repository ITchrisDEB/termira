//! Importer of `wezterm.lua` (WezTerm configuration, written from the public documentation at wezterm.org).
//!
//! WezTerm's configuration is a Lua program. termira does not embed Lua: this importer reads the
//! **literal** part of the file — `config.KEY = VALUE` assignments (on the object of
//! `wezterm.config_builder()` or on a plain table), a returned table (`return { ... }`),
//! `table.insert(config.keys, { ... })` — whose values are strings, numbers, booleans, tables, and
//! the calls `wezterm.font(...)`, `wezterm.font_with_fallback(...)`, `wezterm.action.X ...`.
//! Everything computed at run time (functions, event handlers `wezterm.on`, conditions,
//! concatenations, `require`d modules) is reported as not translated.

use super::themes::parse_color;
use super::{make_chord, Ctx, Imported};
use crate::{CloseOnExit, CursorShape, Leader, Renderer, TabBar};

// ---------------------------------------------------------------- Lua subset: tokens

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Name(String),
    Str(String),
    Num(f64),
    Sym(&'static str),
}

const SYMS: &[&str] = &[
    "...", "..", "==", "~=", "<=", ">=", "//", "::", "<<", ">>", "=", ".", ",", ";", "(", ")", "{", "}", "[", "]", ":", "#",
    "+", "-", "*", "/", "%", "^", "<", ">", "&", "|", "~",
];

/// `[[`, `[=[`, ... at `i`: the number of `=` of the long bracket.
fn long_open(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&b'[') {
        return None;
    }
    let mut j = i + 1;
    while b.get(j) == Some(&b'=') {
        j += 1;
    }
    (b.get(j) == Some(&b'[')).then_some(j - i - 1)
}

/// Body of a long bracket opened at `i` (level `lvl`), and the index after its end.
fn long_body(s: &str, i: usize, lvl: usize) -> (String, usize) {
    let start = i + lvl + 2;
    let close = format!("]{}]", "=".repeat(lvl));
    match s[start..].find(&close) {
        Some(e) => {
            let body = s[start..start + e].strip_prefix('\n').unwrap_or(&s[start..start + e]);
            (body.to_string(), start + e + close.len())
        }
        None => (s[start..].to_string(), s.len()),
    }
}

fn lex(s: &str) -> Vec<Tok> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if s[i..].starts_with("--") {
            match long_open(b, i + 2) {
                Some(lvl) => i = long_body(s, i + 2, lvl).1,
                None => i = s[i..].find('\n').map(|n| i + n).unwrap_or(b.len()),
            }
        } else if c == b'"' || c == b'\'' {
            let (text, next) = short_string(s, i);
            out.push(Tok::Str(text));
            i = next;
        } else if let Some(lvl) = long_open(b, i) {
            let (text, next) = long_body(s, i, lvl);
            out.push(Tok::Str(text));
            i = next;
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let mut j = i;
            let hex = s[i..].starts_with("0x") || s[i..].starts_with("0X");
            if hex {
                j += 2;
            }
            while j < b.len() {
                let d = b[j];
                let exp = !hex && (d == b'e' || d == b'E');
                if d.is_ascii_alphanumeric() || d == b'.' || ((d == b'+' || d == b'-') && matches!(b[j - 1], b'e' | b'E') && !hex) || exp {
                    j += 1;
                } else {
                    break;
                }
            }
            let t = &s[i..j];
            let v = if hex { i64::from_str_radix(&t[2..], 16).ok().map(|x| x as f64) } else { t.parse::<f64>().ok() };
            out.push(v.map(Tok::Num).unwrap_or_else(|| Tok::Name(t.to_string())));
            i = j;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            out.push(Tok::Name(s[i..j].to_string()));
            i = j;
        } else if let Some(sym) = SYMS.iter().find(|x| s[i..].starts_with(**x)) {
            out.push(Tok::Sym(sym));
            i += sym.len();
        } else {
            // Unknown byte (non-ASCII outside a string): skip the whole character.
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

fn short_string(s: &str, start: usize) -> (String, usize) {
    let q = s.as_bytes()[start] as char;
    let mut out = String::new();
    let mut it = s[start + 1..].char_indices();
    while let Some((k, ch)) = it.next() {
        match ch {
            c if c == q => return (out, start + 1 + k + 1),
            '\n' => return (out, start + 1 + k),
            '\\' => match it.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, 'r')) => out.push('\r'),
                Some((_, 'a')) => out.push('\x07'),
                Some((_, 'e')) => out.push('\x1b'),
                Some((_, '0')) => out.push('\0'),
                Some((_, c)) => out.push(c),
                None => break,
            },
            c => out.push(c),
        }
    }
    (out, s.len())
}

// ---------------------------------------------------------------- Lua subset: values

#[derive(Debug, Clone, PartialEq)]
enum V {
    Str(String),
    Num(f64),
    Bool(bool),
    Nil,
    /// Positional items, then `name = value` fields (in source order).
    Table(Vec<V>, Vec<(String, V)>),
    /// `a.b.c` (a reference: `wezterm.action.Copy`, a local variable...).
    Path(Vec<String>),
    /// `a.b(args)`, `a.b 'x'`, `a.b { ... }`.
    Call(Vec<String>, Vec<V>),
    /// Computed at run time: the reason.
    Dynamic(&'static str),
}

impl V {
    fn str(&self) -> Option<&str> {
        if let V::Str(s) = self { Some(s) } else { None }
    }
    fn num(&self) -> Option<f64> {
        match self {
            V::Num(n) => Some(*n),
            V::Str(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    fn bool(&self) -> Option<bool> {
        if let V::Bool(b) = self { Some(*b) } else { None }
    }
    fn field(&self, name: &str) -> Option<&V> {
        match self {
            V::Table(_, m) => m.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }
    fn items(&self) -> &[V] {
        match self {
            V::Table(a, _) => a,
            _ => &[],
        }
    }
}

const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or",
    "repeat", "return", "then", "true", "until", "while",
];

const BINOPS: &[&str] = &["..", "==", "~=", "<=", ">=", "//", "<<", ">>", "+", "-", "*", "/", "%", "^", "<", ">", "&", "|", "~"];

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn peek_at(&self, n: usize) -> Option<&Tok> {
        self.t.get(self.i + n)
    }
    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sym(x)) if *x == s)
    }
    fn is_name(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Name(x)) if x == s)
    }
    fn eat_sym(&mut self, s: &str) -> bool {
        let ok = self.is_sym(s);
        if ok {
            self.i += 1;
        }
        ok
    }
    fn name(&mut self) -> Option<String> {
        match self.peek() {
            Some(Tok::Name(n)) if !KEYWORDS.contains(&n.as_str()) => {
                let n = n.clone();
                self.i += 1;
                Some(n)
            }
            _ => None,
        }
    }

    /// Skip a `function ... end` body (the `function` keyword already consumed).
    fn skip_block(&mut self) {
        let mut depth = 1usize;
        while let Some(t) = self.peek().cloned() {
            self.i += 1;
            if let Tok::Name(n) = t {
                match n.as_str() {
                    "function" | "if" | "do" | "repeat" => depth += 1,
                    "end" | "until" => {
                        depth -= 1;
                        if depth == 0 {
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Skip a balanced `(...)`, `{...}` or `[...]` group whose opening symbol is next.
    fn skip_group(&mut self) {
        let mut depth = 0i32;
        while let Some(t) = self.peek().cloned() {
            self.i += 1;
            match t {
                Tok::Sym("(" | "{" | "[") => depth += 1,
                Tok::Sym(")" | "}" | "]") => {
                    depth -= 1;
                    if depth <= 0 {
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    fn expr(&mut self) -> V {
        let mut v = self.unary();
        loop {
            let bin = match self.peek() {
                Some(Tok::Sym(s)) => BINOPS.contains(s),
                Some(Tok::Name(n)) => n == "and" || n == "or",
                _ => false,
            };
            if !bin {
                return v;
            }
            self.i += 1;
            self.unary();
            v = V::Dynamic("Lua expression computed at run time");
        }
    }

    fn unary(&mut self) -> V {
        if self.eat_sym("-") {
            return match self.unary() {
                V::Num(n) => V::Num(-n),
                _ => V::Dynamic("Lua expression computed at run time"),
            };
        }
        if self.is_name("not") || self.is_sym("#") || self.is_sym("~") {
            self.i += 1;
            self.unary();
            return V::Dynamic("Lua expression computed at run time");
        }
        self.primary()
    }

    fn primary(&mut self) -> V {
        let Some(t) = self.peek().cloned() else { return V::Nil };
        match t {
            Tok::Str(s) => {
                self.i += 1;
                V::Str(s)
            }
            Tok::Num(n) => {
                self.i += 1;
                V::Num(n)
            }
            Tok::Sym("{") => self.table(),
            Tok::Sym("(") => {
                self.i += 1;
                let v = self.expr();
                self.eat_sym(")");
                self.suffixes(v)
            }
            Tok::Sym("...") => {
                self.i += 1;
                V::Dynamic("Lua expression computed at run time")
            }
            Tok::Name(n) => match n.as_str() {
                "true" | "false" => {
                    self.i += 1;
                    V::Bool(n == "true")
                }
                "nil" => {
                    self.i += 1;
                    V::Nil
                }
                "function" => {
                    self.i += 1;
                    self.skip_block();
                    V::Dynamic("Lua function")
                }
                _ if KEYWORDS.contains(&n.as_str()) => V::Dynamic("Lua statement"),
                _ => {
                    self.i += 1;
                    self.suffixes(V::Path(vec![n]))
                }
            },
            Tok::Sym(_) => {
                self.i += 1;
                V::Dynamic("Lua expression computed at run time")
            }
        }
    }

    /// `.name`, `[expr]`, `:method(...)`, and the call forms `(args)`, `'str'`, `{table}`.
    fn suffixes(&mut self, mut v: V) -> V {
        loop {
            if self.is_sym(".") && matches!(self.peek_at(1), Some(Tok::Name(_))) {
                self.i += 1;
                let n = self.name().unwrap_or_default();
                v = match v {
                    V::Path(mut p) => {
                        p.push(n);
                        V::Path(p)
                    }
                    _ => V::Dynamic("Lua expression computed at run time"),
                };
            } else if self.is_sym("[") {
                self.skip_group();
                v = V::Dynamic("Lua expression computed at run time");
            } else if self.is_sym(":") {
                self.i += 1;
                self.name();
                v = V::Dynamic("Lua method call");
            } else if self.is_sym("(") || self.is_sym("{") || matches!(self.peek(), Some(Tok::Str(_))) {
                let args = if self.eat_sym("(") {
                    let mut a = Vec::new();
                    while !self.is_sym(")") && self.peek().is_some() {
                        a.push(self.expr());
                        if !self.eat_sym(",") {
                            break;
                        }
                    }
                    self.eat_sym(")");
                    a
                } else {
                    vec![self.primary_arg()]
                };
                v = match v {
                    V::Path(p) => V::Call(p, args),
                    _ => V::Dynamic("Lua expression computed at run time"),
                };
            } else {
                return v;
            }
        }
    }

    fn primary_arg(&mut self) -> V {
        match self.peek().cloned() {
            Some(Tok::Str(s)) => {
                self.i += 1;
                V::Str(s)
            }
            _ => self.table(),
        }
    }

    fn table(&mut self) -> V {
        self.eat_sym("{");
        let (mut arr, mut map) = (Vec::new(), Vec::new());
        while !self.is_sym("}") && self.peek().is_some() {
            if self.is_sym("[") {
                // `[expr] = value`: only a string key is kept.
                self.i += 1;
                let k = self.expr();
                self.eat_sym("]");
                self.eat_sym("=");
                let v = self.expr();
                if let V::Str(k) = k {
                    map.push((k, v));
                }
            } else if matches!(self.peek(), Some(Tok::Name(_))) && matches!(self.peek_at(1), Some(Tok::Sym("="))) {
                let k = self.name().unwrap_or_default();
                self.i += 1;
                map.push((k, self.expr()));
            } else {
                let before = self.i;
                arr.push(self.expr());
                if self.i == before {
                    self.i += 1;
                }
            }
            if !self.eat_sym(",") && !self.eat_sym(";") {
                break;
            }
        }
        // Resynchronise on the closing brace when the content was not understood.
        while !self.is_sym("}") && self.peek().is_some() {
            if self.is_sym("{") || self.is_sym("(") || self.is_sym("[") {
                self.skip_group();
            } else {
                self.i += 1;
            }
        }
        self.eat_sym("}");
        V::Table(arr, map)
    }
}

/// What the top level of the file assigns to the configuration, in order.
#[derive(Default)]
struct Script {
    /// (key, value); nested assignments (`config.colors.split = x`) become `colors = { split = x }`.
    sets: Vec<(String, V)>,
    /// `wezterm.on('event', ...)` handlers.
    events: Vec<String>,
    /// `require 'module'` calls.
    requires: Vec<String>,
    /// A configuration object was found (`config_builder()`, a table returned or assigned).
    found: bool,
}

fn wrap(path: &[String], v: V) -> V {
    path.iter().rev().fold(v, |acc, k| V::Table(vec![], vec![(k.clone(), acc)]))
}

fn read_script(text: &str) -> Script {
    let mut p = P { t: lex(text), i: 0 };
    let mut sc = Script::default();
    let mut cfg_vars: Vec<String> = Vec::new();
    let mut locals: Vec<(String, V)> = Vec::new();
    let resolve = |locals: &Vec<(String, V)>, v: V| -> V {
        if let V::Path(ref path) = v {
            if path.len() == 1 {
                if let Some((_, val)) = locals.iter().rev().find(|(n, _)| n == &path[0]) {
                    return val.clone();
                }
            }
        }
        v
    };
    let is_builder = |v: &V| matches!(v, V::Call(p, _) if p.last().is_some_and(|n| n == "config_builder"));
    while p.i < p.t.len() {
        let start = p.i;
        // `local NAME = value`
        if p.is_name("local") {
            p.i += 1;
            if p.is_name("function") {
                p.i += 1;
                p.name();
                p.skip_block();
                continue;
            }
            let mut names = Vec::new();
            while let Some(n) = p.name() {
                names.push(n);
                if !p.eat_sym(",") {
                    break;
                }
            }
            if p.eat_sym("=") {
                let v = p.expr();
                if names.len() == 1 {
                    record(&mut sc, &mut cfg_vars, &mut locals, &names[0], v, &is_builder);
                }
            }
            continue;
        }
        if p.is_name("function") {
            p.i += 1;
            p.skip_block();
            continue;
        }
        if p.is_name("return") {
            p.i += 1;
            let v = p.expr();
            if let V::Table(..) = v {
                apply_table(&mut sc, v);
            }
            continue;
        }
        let starts_with_name = matches!(p.peek(), Some(Tok::Name(n)) if !KEYWORDS.contains(&n.as_str()));
        if starts_with_name {
            // Statement starting with a name: an assignment or a call.
            let lhs = p.expr();
            if p.eat_sym("=") {
                let v = resolve(&locals, p.expr());
                if let V::Path(path) = lhs {
                    if path.len() == 1 {
                        record(&mut sc, &mut cfg_vars, &mut locals, &path[0], v, &is_builder);
                    } else if cfg_vars.contains(&path[0]) {
                        let v = wrap(&path[2..], v);
                        sc.sets.push((path[1].clone(), v));
                    }
                }
            } else if let V::Call(f, args) = lhs {
                let fname = f.join(".");
                if f.last().is_some_and(|x| x == "on") && f.len() == 2 {
                    if let Some(ev) = args.first().and_then(V::str) {
                        sc.events.push(ev.to_string());
                    }
                } else if fname == "table.insert" {
                    if let [V::Path(target), item] = args.as_slice() {
                        if target.len() >= 2 && cfg_vars.contains(&target[0]) {
                            let item = resolve(&locals, item.clone());
                            sc.sets.push((target[1].clone(), wrap(&target[2..], V::Table(vec![item], vec![]))));
                        }
                    }
                }
                collect_requires(&mut sc, &V::Call(f, args));
            }
            if p.i == start {
                p.i += 1;
            }
            continue;
        }
        p.i += 1;
    }
    for (_, v) in &locals {
        collect_requires(&mut sc, v);
    }
    sc
}

fn collect_requires(sc: &mut Script, v: &V) {
    let V::Call(f, args) = v else { return };
    if f.len() != 1 || f[0] != "require" {
        return;
    }
    if let Some(m) = args.first().and_then(V::str) {
        if m != "wezterm" && !sc.requires.iter().any(|x| x == m) {
            sc.requires.push(m.to_string());
        }
    }
}

fn record(sc: &mut Script, cfg_vars: &mut Vec<String>, locals: &mut Vec<(String, V)>, name: &str, v: V, is_builder: &dyn Fn(&V) -> bool) {
    if is_builder(&v) {
        cfg_vars.push(name.to_string());
        sc.found = true;
    } else if matches!(&v, V::Table(_, m) if !m.is_empty()) && (name == "config" || name == "c" || name == "cfg") {
        cfg_vars.push(name.to_string());
        apply_table(sc, v.clone());
    }
    collect_requires(sc, &v);
    locals.push((name.to_string(), v));
}

fn apply_table(sc: &mut Script, v: V) {
    if let V::Table(_, m) = v {
        sc.found = true;
        sc.sets.extend(m);
    }
}

// ---------------------------------------------------------------- Translation

pub fn from_wezterm(text: &str) -> Imported {
    let sc = read_script(text);
    let mut c = Ctx::new("wezterm");
    if !sc.found {
        c.rep.unmapped("config", "no `wezterm.config_builder()` object nor returned table found");
    }
    // `font_size` first: other keys (padding in cells, window size) depend on it.
    let mut sets = sc.sets;
    sets.sort_by_key(|(k, _)| k != "font_size" && k != "line_height");
    let mut leader: Option<(String, Option<f64>)> = None;
    let mut tab_enable: Option<bool> = None;
    let mut tab_hide_single: Option<bool> = None;
    let mut cols_rows: (Option<u32>, Option<u32>) = (None, None);
    let mut keys: Vec<V> = Vec::new();
    for (k, v) in sets {
        if let V::Dynamic(why) = v {
            c.rep.unmapped(&k, format!("{why}: not translated"));
            continue;
        }
        match k.as_str() {
            "font" => font(&mut c, &k, &v),
            "font_size" => match v.num() {
                Some(n) if n > 0.0 => {
                    c.profile().font_size = n as f32;
                    c.rep.converted(&k, format!("{n}"));
                }
                _ => c.rep.unmapped(&k, "unreadable value"),
            },
            "line_height" => match v.num() {
                Some(n) if n > 0.0 => {
                    c.profile().line_height = (n as f32).clamp(0.5, 3.0);
                    c.rep.converted(&k, format!("{n}"));
                }
                _ => c.rep.unmapped(&k, "unreadable value"),
            },
            "color_scheme" => match v.str() {
                Some(name) => color_scheme(&mut c, &k, name),
                None => c.rep.unmapped(&k, "unreadable value"),
            },
            "colors" => colors(&mut c, &v),
            "window_background_opacity" => match v.num() {
                Some(n) => {
                    c.profile().opacity = (n as f32).clamp(0.0, 1.0);
                    c.rep.converted(&k, format!("{n}"));
                }
                None => c.rep.unmapped(&k, "unreadable value"),
            },
            "window_padding" => padding(&mut c, &k, &v),
            "enable_tab_bar" => tab_enable = v.bool(),
            "hide_tab_bar_if_only_one_tab" => tab_hide_single = v.bool(),
            "scrollback_lines" => match v.num() {
                Some(n) if n >= 0.0 => {
                    c.profile().scrollback_lines = n as usize;
                    c.rep.converted(&k, format!("{n}"));
                }
                _ => c.rep.unmapped(&k, "unreadable value"),
            },
            "default_prog" => {
                let args: Vec<String> = v.items().iter().filter_map(|x| x.str().map(str::to_string)).collect();
                if args.is_empty() || args.len() != v.items().len() {
                    c.rep.unmapped(&k, "expected a list of strings");
                } else {
                    c.profile().shell = Some(args[0].clone());
                    c.profile().shell_args = args[1..].to_vec();
                    c.rep.converted(&k, args.join(" "));
                }
            }
            "default_cwd" => match v.str() {
                Some(d) => {
                    c.profile().cwd = d.to_string();
                    c.rep.converted(&k, d);
                }
                None => c.rep.unmapped(&k, "unreadable value"),
            },
            "set_environment_variables" => {
                if let V::Table(_, m) = &v {
                    for (name, val) in m {
                        match val.str() {
                            Some(s) => {
                                c.profile().env.insert(name.clone(), s.to_string());
                                c.rep.converted(&format!("{k}.{name}"), s);
                            }
                            None => c.rep.unmapped(&format!("{k}.{name}"), "value is not a string"),
                        }
                    }
                }
            }
            "initial_cols" => cols_rows.0 = v.num().map(|n| n as u32),
            "initial_rows" => cols_rows.1 = v.num().map(|n| n as u32),
            "default_cursor_style" => match v.str() {
                Some(s) => {
                    let shape = if s.ends_with("Bar") {
                        CursorShape::Beam
                    } else if s.ends_with("Underline") {
                        CursorShape::Underline
                    } else {
                        CursorShape::Block
                    };
                    c.profile().cursor_shape = shape;
                    c.profile().cursor_blink = s.starts_with("Blinking");
                    c.rep.converted(&k, s);
                }
                None => c.rep.unmapped(&k, "unreadable value"),
            },
            "cursor_blink_rate" => match v.num() {
                Some(n) if n <= 0.0 => {
                    c.profile().cursor_blink = false;
                    c.rep.converted(&k, "0: no blinking");
                }
                Some(_) => c.rep.approximated(&k, "blinking rate is not configurable (blinking follows default_cursor_style)"),
                None => c.rep.unmapped(&k, "unreadable value"),
            },
            "audible_bell" => {
                if v.str() == Some("Disabled") {
                    c.rep.converted(&k, "Disabled");
                } else {
                    c.rep.unmapped(&k, "the audible bell is not supported (visual bell is used)");
                }
            }
            "visual_bell" => c.rep.approximated(&k, "fade timings are not configurable: visual bell kept"),
            "window_decorations" => match v.str() {
                Some(s) if !s.split('|').any(|x| x.trim() == "TITLE") => {
                    c.cfg.window.borderless = true;
                    if s.trim() == "NONE" {
                        c.rep.converted(&k, s);
                    } else {
                        c.rep.approximated(&k, format!("`{s}`: title bar removed (borderless window)"));
                    }
                }
                Some(s) => c.rep.converted(&k, s),
                None => c.rep.unmapped(&k, "unreadable value"),
            },
            "inactive_pane_hsb" => match v.field("brightness").and_then(V::num) {
                Some(b) => {
                    let dim = (((1.0 - b) * 100.0).round() / 100.0).clamp(0.0, 0.9) as f32;
                    c.profile().unfocused_dim = dim;
                    c.rep.approximated(&k, format!("brightness {b} becomes unfocused_dim {dim:.2}; hue and saturation ignored"));
                }
                None => c.rep.unmapped(&k, "only `brightness` has an equivalent"),
            },
            "front_end" => match v.str() {
                Some("Software") => {
                    c.cfg.window.renderer = Renderer::Software;
                    c.rep.converted(&k, "Software");
                }
                Some(s @ ("OpenGL" | "WebGpu")) => {
                    c.cfg.window.renderer = Renderer::Gpu;
                    c.rep.approximated(&k, format!("{s}: GPU renderer (wgpu)"));
                }
                _ => c.rep.unmapped(&k, "unreadable value"),
            },
            "exit_behavior" => {
                let m = match v.str() {
                    Some("Close") => Some(CloseOnExit::Always),
                    Some("CloseOnCleanExit") => Some(CloseOnExit::Clean),
                    Some("Hold") => Some(CloseOnExit::Never),
                    _ => None,
                };
                match m {
                    Some(m) => {
                        c.profile().close_on_exit = m;
                        c.rep.converted(&k, v.str().unwrap_or_default());
                    }
                    None => c.rep.unmapped(&k, "unreadable value"),
                }
            }
            "window_close_confirmation" => match v.str() {
                Some("NeverPrompt") => {
                    c.cfg.general.confirm_close = false;
                    c.rep.converted(&k, "NeverPrompt");
                }
                Some("AlwaysPrompt") => {
                    c.cfg.general.confirm_close = true;
                    c.rep.converted(&k, "AlwaysPrompt");
                }
                _ => c.rep.unmapped(&k, "unreadable value"),
            },
            "bold_brightens_ansi_colors" => {
                let on = match (&v, v.str()) {
                    (V::Bool(b), _) => Some(*b),
                    (_, Some("No")) => Some(false),
                    (_, Some("BrightAndBold" | "BrightOnly")) => Some(true),
                    _ => None,
                };
                match on {
                    Some(b) => {
                        c.profile().bold_is_bright = b;
                        c.rep.converted(&k, format!("{b}"));
                    }
                    None => c.rep.unmapped(&k, "unreadable value"),
                }
            }
            "automatically_reload_config" => match v.bool() {
                Some(b) => {
                    c.cfg.general.watch_config = b;
                    c.rep.converted(&k, format!("{b}"));
                }
                None => c.rep.unmapped(&k, "unreadable value"),
            },
            "leader" => match (v.field("key").and_then(V::str), v.field("mods").and_then(V::str)) {
                (Some(key), mods) => {
                    let m: Vec<&str> = mods.unwrap_or("").split('|').map(str::trim).filter(|x| *x != "NONE").collect();
                    match make_chord(&m, &key_name(key)) {
                        Some(ch) => leader = Some((ch, v.field("timeout_milliseconds").and_then(V::num))),
                        None => c.rep.unmapped(&k, format!("key `{}{key}` is not representable", mods.map(|m| format!("{m}+")).unwrap_or_default())),
                    }
                }
                _ => c.rep.unmapped(&k, "expected `{ key = ..., mods = ... }`"),
            },
            "keys" => keys.extend(v.items().iter().cloned()),
            "disable_default_key_bindings" => c.rep.unmapped(&k, "default key bindings cannot be cleared; rebind them explicitly"),
            "key_tables" => c.rep.unmapped(&k, "key tables are not translated: write them as `table:NAME` in [keybindings]"),
            "use_fancy_tab_bar" | "tab_bar_at_bottom" | "tab_max_width" | "show_tab_index_in_tab_bar" | "show_new_tab_button_in_tab_bar"
            | "window_frame" | "tab_bar_style" => c.rep.unmapped(&k, "tab bar styling is not configurable"),
            "launch_menu" => c.rep.unmapped(&k, "write the entries as [[launcher]] items"),
            "ssh_domains" | "unix_domains" | "tls_clients" | "tls_servers" | "wsl_domains" | "exec_domains" => {
                c.rep.unmapped(&k, "write the domains as [[domains]] entries")
            }
            "hyperlink_rules" => c.rep.unmapped(&k, "write the rules as [[hints.rules]] entries"),
            "term" => c.rep.unmapped(&k, "TERM is fixed (xterm-256color, or termira's terminfo when installed)"),
            _ => c.rep.unmapped(&k, "no equivalent"),
        }
    }
    match (tab_enable, tab_hide_single) {
        (Some(false), _) => {
            c.cfg.window.tab_bar = TabBar::Never;
            c.rep.converted("enable_tab_bar", "false");
        }
        (_, Some(true)) => {
            c.cfg.window.tab_bar = TabBar::Auto;
            c.rep.converted("hide_tab_bar_if_only_one_tab", "true");
        }
        (_, Some(false)) => {
            c.cfg.window.tab_bar = TabBar::Always;
            c.rep.converted("hide_tab_bar_if_only_one_tab", "false");
        }
        (Some(true), None) => {
            c.cfg.window.tab_bar = TabBar::Always;
            c.rep.converted("enable_tab_bar", "true (WezTerm shows the bar even with one tab)");
        }
        (None, None) => {}
    }
    match cols_rows {
        (Some(w), Some(h)) => c.set_window_cells("initial_cols/initial_rows", w, h),
        (Some(w), None) => c.set_window_cells("initial_cols/initial_rows", w, 24),
        (None, Some(h)) => c.set_window_cells("initial_cols/initial_rows", 80, h),
        (None, None) => {}
    }
    if let Some((ch, timeout)) = &leader {
        let timeout_ms = timeout.map(|t| t.clamp(100.0, 10_000.0) as u32).unwrap_or(1000);
        c.cfg.leader = Some(Leader { key: ch.clone(), timeout_ms });
        c.rep.converted("leader", format!("{ch}, {timeout_ms} ms"));
    }
    for (i, entry) in keys.iter().enumerate() {
        key_entry(&mut c, i, entry, leader.is_some());
    }
    for ev in &sc.events {
        let why = match ev.as_str() {
            "format-tab-title" => "Lua event handlers are not translated; for tab titles see window.tab_title_template",
            "update-status" | "update-right-status" => "Lua event handlers are not translated; for a status line see [window.status_bar]",
            _ => "Lua event handlers are not translated",
        };
        c.rep.unmapped(&format!("wezterm.on('{ev}')"), why);
    }
    for m in &sc.requires {
        c.rep.unmapped(&format!("require '{m}'"), "Lua modules are not followed: import what they set by hand");
    }
    c.finish()
}

fn font(c: &mut Ctx, k: &str, v: &V) {
    let (fname, args) = match v {
        V::Call(p, a) => (p.last().map(String::as_str).unwrap_or(""), a.as_slice()),
        _ => {
            c.rep.unmapped(k, "expected `wezterm.font(...)`");
            return;
        }
    };
    let first = match fname {
        "font" => args.first(),
        "font_with_fallback" => args.first().and_then(|t| t.items().first()),
        _ => None,
    };
    let family = match first {
        Some(V::Str(s)) => Some(s.clone()),
        Some(t @ V::Table(..)) => t.field("family").and_then(V::str).map(str::to_string),
        _ => None,
    };
    let Some(family) = family else {
        c.rep.unmapped(k, "unreadable font");
        return;
    };
    c.profile().font_family = family.clone();
    let has_attrs = args.len() > 1 || first.is_some_and(|f| matches!(f, V::Table(_, m) if m.len() > 1));
    let fallbacks = fname == "font_with_fallback" && args.first().is_some_and(|t| t.items().len() > 1);
    if has_attrs || fallbacks {
        c.rep.approximated(k, format!("{family}: weight/style attributes and fallback fonts ignored (fontconfig fallback is used)"));
    } else {
        c.rep.converted(k, family);
    }
}

/// WezTerm schemes named like a built-in termira theme. The built-in WezTerm list holds about a
/// thousand schemes: the others must be imported from their file (`termira theme import`).
fn color_scheme(c: &mut Ctx, k: &str, name: &str) {
    let norm: String = name.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    let table = [
        ("tokyonight", "tokyo-night"),
        ("catppuccinmocha", "catppuccin-mocha"),
        ("catppuccinlatte", "catppuccin-latte"),
        ("dracula", "dracula"),
        ("gruvboxdark", "gruvbox-dark"),
        ("nord", "nord"),
        ("onedark", "one-dark"),
        ("solarizeddark", "solarized-dark"),
        ("solarizedlight", "solarized-light"),
        ("tango", "tango"),
    ];
    let hit = table.iter().find(|(n, _)| norm == *n).map(|x| (x.1, true)).or_else(|| {
        // Variants such as "Dracula (Official)", "Solarized Dark (Gogh)", "OneDark (base16)".
        table.iter().find(|(n, _)| norm.starts_with(n)).map(|x| (x.1, false))
    });
    match hit {
        Some((ours, exact)) => {
            c.profile().set_theme(ours);
            if exact {
                c.rep.converted(k, format!("{name} -> {ours}"));
            } else {
                c.rep.approximated(k, format!("{name}: close built-in theme {ours}"));
            }
        }
        None => c.rep.unmapped(k, format!("no built-in theme `{name}`: import the scheme file with `termira theme import`")),
    }
}

fn colors(c: &mut Ctx, v: &V) {
    let V::Table(_, m) = v else {
        c.rep.unmapped("colors", "expected a table");
        return;
    };
    for (name, val) in m {
        let key = format!("colors.{name}");
        let one = |val: &V| val.str().and_then(parse_color);
        match name.as_str() {
            "foreground" | "background" | "cursor_bg" | "selection_fg" | "selection_bg" | "split" => {
                let Some(col) = one(val) else {
                    c.rep.unmapped(&key, "unreadable colour");
                    continue;
                };
                match name.as_str() {
                    "foreground" => c.theme.foreground = Some(col),
                    "background" => c.theme.background = Some(col),
                    "cursor_bg" => c.theme.cursor = Some(col),
                    "selection_fg" => c.theme.selection_fg = Some(col),
                    "selection_bg" => c.theme.selection_bg = Some(col),
                    _ => c.cfg.window.separator_color = val.str().unwrap_or_default().to_string(),
                }
                c.rep.converted(&key, val.str().unwrap_or_default());
            }
            "ansi" | "brights" => {
                let base = if name == "ansi" { 0 } else { 8 };
                for (i, x) in val.items().iter().take(8).enumerate() {
                    match one(x) {
                        Some(col) => c.theme.palette[base + i] = Some(col),
                        None => c.rep.unmapped(&format!("{key}[{}]", i + 1), "unreadable colour"),
                    }
                }
                c.rep.converted(&key, format!("{} colours", val.items().len().min(8)));
            }
            "cursor_fg" | "cursor_border" => c.rep.approximated(&key, "cursor text and border colours are derived"),
            _ => c.rep.unmapped(&key, "no equivalent"),
        }
    }
}

fn padding(c: &mut Ctx, k: &str, v: &V) {
    let size = c.profile().font_size;
    let px = |x: &V, horizontal: bool| -> Option<(f32, bool)> {
        if let Some(n) = x.num() {
            return Some((n as f32, true));
        }
        let s = x.str()?.trim();
        if let Some(n) = s.strip_suffix("px") {
            return n.trim().parse().ok().map(|n| (n, true));
        }
        if let Some(n) = s.strip_suffix("pt") {
            return n.trim().parse::<f32>().ok().map(|n| (n * 96.0 / 72.0, false));
        }
        if let Some(n) = s.strip_suffix("cell") {
            // Cell estimate as in `set_window_cells`: 0.8 x 1.6 font size.
            let cell = if horizontal { size * 0.8 } else { size * 1.6 };
            return n.trim().parse::<f32>().ok().map(|n| (n * cell, false));
        }
        None
    };
    let sides: Vec<Option<(f32, bool)>> =
        ["left", "right", "top", "bottom"].iter().map(|s| v.field(s).and_then(|x| px(x, *s == "left" || *s == "right"))).collect();
    let Some((left, exact)) = sides[0].or(sides[2]) else {
        c.rep.unmapped(k, "unreadable padding (percentages are not supported)");
        return;
    };
    c.profile().padding = left.max(0.0);
    let same = sides.iter().flatten().all(|(x, _)| (x - left).abs() < 0.01);
    if same && exact {
        c.rep.converted(k, format!("{left} px"));
    } else {
        c.rep.approximated(k, format!("one value for every side: {left:.1} px"));
    }
}

/// WezTerm key names (`LeftArrow`, `PageUp`, `phys:A`, `mapped:a`...) to termira names.
fn key_name(k: &str) -> String {
    let k = k.strip_prefix("mapped:").or_else(|| k.strip_prefix("phys:")).unwrap_or(k);
    match k {
        "LeftArrow" => "left".into(),
        "RightArrow" => "right".into(),
        "UpArrow" => "up".into(),
        "DownArrow" => "down".into(),
        " " => "space".into(),
        _ => k.to_lowercase(),
    }
}

/// A `wezterm.action` value: (name, argument).
fn action_of(v: &V) -> Option<(String, Option<V>)> {
    match v {
        V::Str(s) => Some((s.clone(), None)),
        V::Path(p) if p.len() >= 2 => Some((p.last()?.clone(), None)),
        V::Call(p, args) => {
            let last = p.last()?;
            if last == "action_callback" {
                return None;
            }
            // Old form: `wezterm.action { SplitHorizontal = { ... } }`.
            if let (true, Some(V::Table(a, m))) = (last == "action", args.first()) {
                if let [(n, arg)] = m.as_slice() {
                    return Some((n.clone(), Some(arg.clone())));
                }
                if let [V::Str(n)] = a.as_slice() {
                    return Some((n.clone(), None));
                }
                return None;
            }
            Some((last.clone(), args.first().cloned()))
        }
        _ => None,
    }
}

/// (termira action, approximated?) for a WezTerm action.
fn map_action(name: &str, arg: Option<&V>) -> Result<(String, Option<String>), String> {
    let s = arg.and_then(V::str);
    let n = arg.and_then(V::num);
    let ok = |a: &str| Ok((a.to_string(), None));
    let approx = |a: &str, why: &str| Ok((a.to_string(), Some(why.to_string())));
    match name {
        "SpawnTab" => ok("new-tab"),
        "SpawnWindow" => ok("new-window"),
        // WezTerm: SplitHorizontal puts the new pane on the right; termira calls that split-vertical.
        "SplitHorizontal" => ok("split-vertical"),
        "SplitVertical" => ok("split-horizontal"),
        "SplitPane" => match arg.and_then(|a| a.field("direction")).and_then(V::str) {
            Some("Left" | "Right") => ok("split-vertical"),
            Some("Up" | "Down") => ok("split-horizontal"),
            _ => Err("unreadable SplitPane direction".into()),
        },
        "CloseCurrentPane" => ok("close-pane"),
        "CloseCurrentTab" => ok("close-tab"),
        "ActivatePaneDirection" => match s {
            Some("Left") => ok("focus-left"),
            Some("Right") => ok("focus-right"),
            Some("Up") => ok("focus-up"),
            Some("Down") => ok("focus-down"),
            Some("Next") => ok("focus-next"),
            Some("Prev") => ok("focus-prev"),
            _ => Err("unreadable direction".into()),
        },
        "AdjustPaneSize" => match arg.and_then(|a| a.items().first()).and_then(V::str) {
            Some("Left") => approx("resize-left", "step size is fixed"),
            Some("Right") => approx("resize-right", "step size is fixed"),
            Some("Up") => approx("resize-up", "step size is fixed"),
            Some("Down") => approx("resize-down", "step size is fixed"),
            _ => Err("unreadable direction".into()),
        },
        "TogglePaneZoomState" => ok("zoom-pane"),
        "ActivateTabRelative" | "ActivateTabRelativeNoWrap" => match n {
            Some(x) if x > 0.0 => ok("next-tab"),
            Some(x) if x < 0.0 => ok("prev-tab"),
            _ => Err("unreadable offset".into()),
        },
        "ActivateTab" => match n {
            Some(x) if (0.0..=8.0).contains(&x) && x.fract() == 0.0 => ok(&format!("goto-tab-{}", x as u8 + 1)),
            _ => Err("only tabs 0 to 8 have an equivalent (goto-tab-1..9)".into()),
        },
        "ActivateLastTab" => ok("last-tab"),
        "MoveTabRelative" => match n {
            Some(x) if x > 0.0 => ok("move-tab-right"),
            Some(x) if x < 0.0 => ok("move-tab-left"),
            _ => Err("unreadable offset".into()),
        },
        "CopyTo" => match s {
            Some("Clipboard" | "ClipboardAndPrimarySelection") => ok("copy"),
            _ => Err("copying to the primary selection only has no equivalent".into()),
        },
        "Copy" => ok("copy"),
        "PasteFrom" => match s {
            Some("Clipboard") => ok("paste"),
            Some("PrimarySelection") => ok("paste-selection"),
            _ => Err("unreadable source".into()),
        },
        "Paste" => ok("paste"),
        "PastePrimarySelection" => ok("paste-selection"),
        "IncreaseFontSize" => ok("font-bigger"),
        "DecreaseFontSize" => ok("font-smaller"),
        "ResetFontSize" => ok("font-reset"),
        "ToggleFullScreen" => ok("toggle-fullscreen"),
        "Search" => {
            if arg.is_some_and(|a| !matches!(a, V::Str(s) if s == "CurrentSelectionOrEmptyString")) {
                approx("search", "the initial pattern is not supported")
            } else {
                ok("search")
            }
        }
        "ShowLauncher" | "ShowLauncherArgs" => ok("launcher"),
        "ShowTabNavigator" => ok("tab-navigator"),
        "ActivateCommandPalette" => ok("command-palette"),
        "ActivateCopyMode" => ok("keyboard-select"),
        "QuickSelect" | "QuickSelectArgs" => approx("hints", "hint mode with the configured rules"),
        "ScrollByPage" => match n {
            Some(x) if x < 0.0 => if x == -1.0 { ok("scroll-page-up") } else { approx("scroll-page-up", "one page per press") },
            Some(x) if x > 0.0 => if x == 1.0 { ok("scroll-page-down") } else { approx("scroll-page-down", "one page per press") },
            _ => Err("unreadable amount".into()),
        },
        "ScrollByLine" => match n {
            Some(x) if x < 0.0 => if x == -1.0 { ok("scroll-line-up") } else { approx("scroll-line-up", "one line per press") },
            Some(x) if x > 0.0 => if x == 1.0 { ok("scroll-line-down") } else { approx("scroll-line-down", "one line per press") },
            _ => Err("unreadable amount".into()),
        },
        "ScrollToTop" => ok("scroll-top"),
        "ScrollToBottom" => ok("scroll-bottom"),
        "ScrollToPrompt" => match n {
            Some(x) if x < 0.0 => ok("prev-prompt"),
            Some(x) if x > 0.0 => ok("next-prompt"),
            _ => Err("unreadable offset".into()),
        },
        "ClearScrollback" => ok("clear-scrollback"),
        "ResetTerminal" => ok("reset-terminal"),
        "ReloadConfiguration" => ok("reload-config"),
        "QuitApplication" => ok("quit"),
        "PaneSelect" => match arg.and_then(|a| a.field("mode")).and_then(V::str) {
            Some("SwapWithActive" | "SwapWithActiveKeepFocus") => ok("pane-swap-select"),
            Some("MoveToNewTab") => ok("move-pane-to-new-tab"),
            Some("Activate") | None => ok("pane-select"),
            Some(m) => Err(format!("mode `{m}` has no equivalent")),
        },
        "RotatePanes" => match s {
            Some("Clockwise") => approx("swap-pane-next", "swaps with the next pane"),
            Some("CounterClockwise") => approx("swap-pane-prev", "swaps with the previous pane"),
            _ => Err("unreadable direction".into()),
        },
        "DisableDefaultAssignment" | "Nop" => Err("unbinding a default key is not representable".into()),
        "ActivateKeyTable" => Err("key tables are not translated: write them as `table:NAME` in [keybindings]".into()),
        "SendString" | "SendKey" | "Multiple" | "EmitEvent" | "PromptInputLine" | "InputSelector" | "SpawnCommandInNewTab"
        | "SpawnCommandInNewWindow" => Err(format!("`{name}` runs custom Lua or commands: not translated")),
        other => Err(format!("action `{other}` has no equivalent")),
    }
}

fn key_entry(c: &mut Ctx, i: usize, e: &V, has_leader: bool) {
    let key = e.field("key").and_then(V::str);
    let mods = e.field("mods").and_then(V::str).unwrap_or("");
    let label = match key {
        Some(k) if mods.is_empty() => format!("keys[{}] {k}", i + 1),
        Some(k) => format!("keys[{}] {mods}+{k}", i + 1),
        None => format!("keys[{}]", i + 1),
    };
    let Some(key) = key else {
        c.rep.unmapped(&label, "entry without `key` (dynamic Lua value?)");
        return;
    };
    let Some((name, arg)) = e.field("action").and_then(action_of) else {
        c.rep.unmapped(&label, "action is a Lua callback or not readable");
        return;
    };
    let (ours, note) = match map_action(&name, arg.as_ref()) {
        Ok(x) => x,
        Err(why) => {
            c.rep.unmapped(&label, why);
            return;
        }
    };
    let parts: Vec<&str> = mods.split('|').map(str::trim).filter(|m| !m.is_empty() && *m != "NONE").collect();
    let leader = parts.iter().any(|m| m.eq_ignore_ascii_case("LEADER"));
    if leader && !has_leader {
        c.rep.unmapped(&label, "uses LEADER but no `leader` is defined");
        return;
    }
    let others: Vec<&str> = parts.into_iter().filter(|m| !m.eq_ignore_ascii_case("LEADER")).collect();
    let Some(mut chord) = make_chord(&others, &key_name(key)) else {
        c.rep.unmapped(&label, format!("key `{key}` with `{mods}` is not representable"));
        return;
    };
    if leader {
        chord = format!("leader+{chord}");
    }
    if c.bind(&label, &ours, &chord) {
        if let Some(why) = note {
            c.rep.approximated(&label, format!("{name} -> {ours}: {why}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::Status;

    #[test]
    fn lexer_strings_comments_numbers() {
        let t = lex("-- c\n--[[ long\n comment ]] x = 'a\\'b' .. [[raw\nz]] + 0x10 - 1.5e1");
        assert_eq!(t[0], Tok::Name("x".into()));
        assert_eq!(t[2], Tok::Str("a'b".into()));
        assert_eq!(t[4], Tok::Str("raw\nz".into()));
        assert_eq!(t[6], Tok::Num(16.0));
        assert_eq!(t[8], Tok::Num(15.0));
    }

    #[test]
    fn config_builder_form() {
        let i = from_wezterm(
            r#"
local wezterm = require 'wezterm'
local config = wezterm.config_builder()
config.font = wezterm.font 'JetBrains Mono'
config.font_size = 13.5
config.color_scheme = 'Tokyo Night'
config.window_background_opacity = 0.9
config.scrollback_lines = 5000
config.default_cursor_style = 'BlinkingBar'
config.hide_tab_bar_if_only_one_tab = true
return config
"#,
        );
        let p = &i.config.profiles["default"];
        assert_eq!(p.font_family, "JetBrains Mono");
        assert_eq!(p.font_size, 13.5);
        assert_eq!(p.dark_theme, "tokyo-night");
        assert_eq!(p.opacity, 0.9);
        assert_eq!(p.scrollback_lines, 5000);
        assert_eq!(p.cursor_shape, CursorShape::Beam);
        assert!(p.cursor_blink);
        assert_eq!(i.config.window.tab_bar, TabBar::Auto);
        assert_eq!(i.report.count(Status::Unmapped), 0, "{}", i.report.render());
    }

    #[test]
    fn returned_table_form() {
        let i = from_wezterm("local wezterm = require 'wezterm'\nreturn {\n  font_size = 11,\n  enable_tab_bar = false,\n  default_prog = { '/bin/zsh', '-l' },\n}\n");
        let p = &i.config.profiles["default"];
        assert_eq!(p.font_size, 11.0);
        assert_eq!(p.shell.as_deref(), Some("/bin/zsh"));
        assert_eq!(p.shell_args, vec!["-l".to_string()]);
        assert_eq!(i.config.window.tab_bar, TabBar::Never);
    }

    #[test]
    fn keys_leader_and_actions() {
        let i = from_wezterm(
            r#"
local wezterm = require 'wezterm'
local act = wezterm.action
local config = wezterm.config_builder()
config.leader = { key = 'a', mods = 'CTRL', timeout_milliseconds = 1500 }
config.keys = {
  { key = 'e', mods = 'CTRL|SHIFT', action = act.SplitPane { direction = 'Right' } },
  { key = 'o', mods = 'CTRL|SHIFT', action = act.SplitPane { direction = 'Down' } },
  { key = '|', mods = 'LEADER|SHIFT', action = act.SplitHorizontal { domain = 'CurrentPaneDomain' } },
  { key = 'LeftArrow', mods = 'ALT', action = act.ActivatePaneDirection 'Left' },
  { key = 'z', mods = 'LEADER', action = 'TogglePaneZoomState' },
  { key = 'c', mods = 'CMD', action = wezterm.action.CopyTo 'Clipboard' },
  { key = 'b', mods = 'CTRL|ALT', action = wezterm.action_callback(function(w, p) end) },
  { key = 'q', mods = 'CTRL|ALT', action = act.SendString 'exit\n' },
}
table.insert(config.keys, { key = 'r', mods = 'LEADER', action = act.RotatePanes 'Clockwise' })
return config
"#,
        );
        let kb = &i.config.keybindings;
        assert_eq!(i.config.leader.as_ref().map(|l| (l.key.as_str(), l.timeout_ms)), Some(("ctrl+a", 1500)));
        assert!(kb["split-vertical"].contains(&"ctrl+shift+e".to_string()));
        assert!(kb["split-vertical"].contains(&"leader+shift+|".to_string()) || kb["split-vertical"].iter().any(|c| c.starts_with("leader+")));
        assert!(kb["split-horizontal"].contains(&"ctrl+shift+o".to_string()));
        assert!(kb["focus-left"].contains(&"alt+left".to_string()));
        assert!(kb["zoom-pane"].contains(&"leader+z".to_string()));
        assert!(kb["copy"].contains(&"super+c".to_string()));
        assert!(kb["swap-pane-next"].contains(&"leader+r".to_string()));
        assert!(i.report.has(Status::Unmapped, "keys[7] CTRL|ALT+b"));
        assert!(i.report.has(Status::Unmapped, "keys[8] CTRL|ALT+q"));
        assert!(i.config.keymap().is_ok());
    }

    #[test]
    fn colors_padding_and_dynamic_values() {
        let i = from_wezterm(
            r#"
local wezterm = require 'wezterm'
local config = {}
if wezterm.config_builder then config = wezterm.config_builder() end
local size = 12
config.font_size = size
config.colors = { foreground = '#c0c0c0', background = 'black', split = '#3daee9',
  ansi = { '#000000', '#cc0000', '#00cc00', '#cccc00', '#0000cc', '#cc00cc', '#00cccc', '#cccccc' } }
config.window_padding = { left = 4, right = 4, top = 4, bottom = 4 }
config.initial_cols = 100
config.initial_rows = 30
config.term = 'wezterm'
config.window_frame = { font = wezterm.font { family = 'Roboto', weight = 'Bold' } }
config.tab_max_width = 2 * 16
wezterm.on('update-status', function(window, pane)
  config.font_size = 99
end)
return config
"#,
        );
        let p = &i.config.profiles["default"];
        assert_eq!(p.font_size, 12.0);
        assert_eq!(p.dark_theme, "imported-wezterm");
        let th = &i.config.themes["imported-wezterm"];
        assert_eq!(th.palette[1], crate::theme::Rgb(0xcc, 0, 0));
        assert_eq!(i.config.window.separator_color, "#3daee9");
        assert_eq!(i.config.profiles["default"].padding, 4.0);
        assert!(i.config.window.width > 0);
        assert!(i.report.has(Status::Unmapped, "term"));
        assert!(i.report.has(Status::Unmapped, "tab_max_width"));
        assert!(i.report.has(Status::Unmapped, "wezterm.on('update-status')"));
        assert!(i.report.has(Status::Converted, "window_padding"));
    }

    #[test]
    fn scheme_variants_and_unknown() {
        assert_eq!(from_wezterm("return { color_scheme = 'Dracula (Official)' }").config.profiles["default"].dark_theme, "dracula");
        let i = from_wezterm("return { color_scheme = 'Batman' }");
        assert_eq!(i.config.profiles["default"].dark_theme, "default-dark");
        assert!(i.report.has(Status::Unmapped, "color_scheme"));
    }

    #[test]
    fn no_config_object() {
        let i = from_wezterm("print('hello')");
        assert!(i.report.has(Status::Unmapped, "config"));
    }
}
