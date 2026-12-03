//! Shared helpers: comparison with the `toml` crate (dev-dependency).
#![allow(dead_code)]

use termira_toml::{Document, Value};

/// Equality between the `termira-toml` tree and that of the `toml` crate.
pub fn same(a: &Value, b: &toml::Value) -> bool {
    match (a, b) {
        (Value::String(x), toml::Value::String(y)) => x == y,
        (Value::Integer(x), toml::Value::Integer(y)) => x == y,
        (Value::Float(x), toml::Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Boolean(x), toml::Value::Boolean(y)) => x == y,
        (Value::Datetime(x), toml::Value::Datetime(y)) => x.to_string() == y.to_string(),
        (Value::Array(x), toml::Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Table(x), toml::Value::Table(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => false,
    }
}

/// Validates a text: same tree as `toml`, identical re-emit, and
/// stable serialization (parse -> text -> parse -> text).
pub fn check_valid(src: &str) {
    let mine = termira_toml::parse(src).unwrap_or_else(|e| panic!("termira-toml rejects:\n{e}\n--- source ---\n{src}"));
    let theirs: toml::Table = src.parse().unwrap_or_else(|e| panic!("toml rejects: {e}"));
    assert!(same(&mine, &toml::Value::Table(theirs.clone())), "different trees\nmine: {mine:?}\ntheirs: {theirs:?}");
    let doc = Document::parse(src).expect("document");
    assert_eq!(doc.to_string(), src, "re-emit not identical");
    let once = termira_toml::to_string(&mine);
    let again = termira_toml::parse(&once).unwrap_or_else(|e| panic!("invalid serialization:\n{e}\n{once}"));
    assert_eq!(termira_toml::to_string(&again), once, "unstable serialization");
    let their_again: toml::Table = once.parse().expect("toml re-reads the output");
    assert!(same(&again, &toml::Value::Table(their_again)));
}

/// Checks an error: line and fragment present in the full rendering.
pub fn check_invalid(src: &str, line: usize, fragment: &str) {
    let err = match termira_toml::parse(src) {
        Ok(v) => panic!("should fail: {src:?} -> {v:?}"),
        Err(e) => e,
    };
    assert_eq!(err.line, line, "wrong line: {err}");
    let shown = err.to_string();
    assert!(shown.contains(fragment), "`{fragment}` missing from:\n{shown}");
}

pub fn doc(src: &str) -> Document {
    Document::parse(src).unwrap_or_else(|e| panic!("{e}"))
}

pub const BASE: &str = "# Config termira\n# second line\n\ndefault_profile = \"default\"   # profile\n\n[appearance]\n# rendering\nrenderer = \"auto\"  # auto | gpu\npadding = 2.0\n\n[general]\nconfirm_close = true\n";
