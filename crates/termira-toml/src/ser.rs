//! Readable serializer: simple values first, then subtables
//! `[a.b]` and arrays of tables `[[a]]`, long arrays over several lines.

use crate::path::is_bare_key;
use crate::value::{Table, Value};

const WIDTH: usize = 80;

/// TOML text of a root table (or inline form for another value).
pub fn to_string(v: &Value) -> String {
    match v {
        Value::Table(t) => {
            let mut out = String::new();
            write_table(&mut out, &[], t, false);
            out
        }
        other => format!("{}\n", inline(other)),
    }
}

/// `[path]` sections of a table, to append to an existing document.
pub(crate) fn section(path: &[String], v: &Value) -> String {
    let mut out = String::new();
    match v {
        Value::Table(t) => write_table(&mut out, path, t, false),
        Value::Array(a) => {
            for el in a {
                if let Value::Table(t) = el {
                    out.push_str(&format!("[[{}]]\n", join_path(path)));
                    write_table(&mut out, path, t, true);
                }
            }
        }
        _ => {}
    }
    out
}

pub(crate) fn join_path(path: &[String]) -> String {
    path.iter().map(|k| key(k)).collect::<Vec<_>>().join(".")
}

/// Key, quoted when necessary.
pub fn key(k: &str) -> String {
    if is_bare_key(k) {
        k.to_string()
    } else {
        basic_string(k)
    }
}

fn is_aot(v: &Value) -> bool {
    matches!(v, Value::Array(a) if !a.is_empty() && a.iter().all(|e| matches!(e, Value::Table(_))))
}

fn write_table(out: &mut String, path: &[String], t: &Table, header_done: bool) {
    let (subs, simple): (Vec<_>, Vec<_>) = t
        .iter()
        .partition(|(_, v)| matches!(v, Value::Table(_)) || is_aot(v));
    let wants_header = !path.is_empty() && !header_done && (!simple.is_empty() || subs.is_empty());
    if wants_header {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&format!("[{}]\n", join_path(path)));
    }
    for (k, v) in simple {
        write_entry(out, k, v);
    }
    for (k, v) in subs {
        let mut p = path.to_vec();
        p.push(k.to_string());
        match v {
            Value::Table(c) => write_table(out, &p, c, false),
            Value::Array(a) => {
                for el in a {
                    if let Value::Table(c) = el {
                        if !out.is_empty() && !out.ends_with("\n\n") {
                            out.push('\n');
                        }
                        out.push_str(&format!("[[{}]]\n", join_path(&p)));
                        write_table(out, &p, c, true);
                    }
                }
            }
            _ => {}
        }
    }
}

fn write_entry(out: &mut String, k: &str, v: &Value) {
    let prefix = format!("{} = ", key(k));
    match v {
        Value::String(s) if s.contains('\n') && !s.contains('\r') => {
            out.push_str(&prefix);
            out.push_str(&multiline_string(s));
        }
        Value::Array(a) if a.len() > 1 && prefix.len() + inline(v).len() > WIDTH => {
            out.push_str(&prefix);
            out.push_str("[\n");
            for el in a {
                out.push_str(&format!("    {},\n", inline(el)));
            }
            out.push(']');
        }
        _ => {
            out.push_str(&prefix);
            out.push_str(&inline(v));
        }
    }
    out.push('\n');
}

/// Single-line form of a value.
pub fn inline(v: &Value) -> String {
    match v {
        Value::String(s) => basic_string(s),
        Value::Integer(i) => i.to_string(),
        Value::Float(f) => float(*f),
        Value::Boolean(b) => b.to_string(),
        Value::Datetime(d) => d.to_string(),
        Value::Array(a) => {
            let items: Vec<String> = a.iter().map(inline).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Table(t) if t.is_empty() => "{}".to_string(),
        Value::Table(t) => {
            let items: Vec<String> = t.iter().map(|(k, v)| format!("{} = {}", key(k), inline(v))).collect();
            format!("{{ {} }}", items.join(", "))
        }
    }
}

fn float(f: f64) -> String {
    if f.is_nan() {
        if f.is_sign_negative() { "-nan" } else { "nan" }.to_string()
    } else if f.is_infinite() {
        if f < 0.0 { "-inf" } else { "inf" }.to_string()
    } else {
        format!("{f:?}")
    }
}

fn escape_into(out: &mut String, c: char, in_multiline: bool) {
    match c {
        '"' if !in_multiline => out.push_str("\\\""),
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\u{8}' => out.push_str("\\b"),
        '\t' => out.push_str("\\t"),
        '\n' if in_multiline => out.push('\n'),
        '\n' => out.push_str("\\n"),
        '\u{c}' => out.push_str("\\f"),
        '\r' => out.push_str("\\r"),
        c if (c as u32) < 0x20 || c == '\u{7f}' => out.push_str(&format!("\\u{:04X}", c as u32)),
        c => out.push(c),
    }
}

/// Escaped basic string `"..."`.
pub fn basic_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        escape_into(&mut out, c, false);
    }
    out.push('"');
    out
}

fn multiline_string(s: &str) -> String {
    let mut out = String::from("\"\"\"\n");
    for c in s.chars() {
        escape_into(&mut out, c, true);
    }
    out.push_str("\"\"\"");
    out
}
