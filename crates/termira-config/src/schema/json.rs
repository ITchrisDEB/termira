//! Generate the JSON Schema (draft 2020-12) from [`KEYS`], with no extra crate.

use std::collections::BTreeMap;

use super::{Key, Kind, Lit, KEYS};

#[derive(Debug)]
enum J {
    Bool(bool),
    Num(f64),
    Int(i64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

impl J {
    fn write(&self, out: &mut String, ind: usize) {
        let pad = |n: usize| "  ".repeat(n);
        match self {
            J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            J::Int(i) => out.push_str(&i.to_string()),
            J::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    out.push_str(&format!("{n:.1}"));
                } else {
                    out.push_str(&format!("{n}"));
                }
            }
            J::Str(s) => out.push_str(&esc(s)),
            J::Arr(a) => {
                if a.is_empty() {
                    out.push_str("[]");
                } else if a.iter().all(|e| !matches!(e, J::Obj(_) | J::Arr(_))) {
                    out.push('[');
                    for (i, e) in a.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        e.write(out, ind);
                    }
                    out.push(']');
                } else {
                    out.push_str("[\n");
                    for (i, e) in a.iter().enumerate() {
                        out.push_str(&pad(ind + 1));
                        e.write(out, ind + 1);
                        out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
                    }
                    out.push_str(&pad(ind));
                    out.push(']');
                }
            }
            J::Obj(o) => {
                if o.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push_str("{\n");
                for (i, (k, v)) in o.iter().enumerate() {
                    out.push_str(&pad(ind + 1));
                    out.push_str(&esc(k));
                    out.push_str(": ");
                    v.write(out, ind + 1);
                    out.push_str(if i + 1 < o.len() { ",\n" } else { "\n" });
                }
                out.push_str(&pad(ind));
                out.push('}');
            }
        }
    }
}

#[derive(Default)]
struct Node {
    children: BTreeMap<String, Node>,
    wildcard: Option<Box<Node>>,
    key: Option<&'static Key>,
    /// The node is an array of objects (`name[]`).
    array: bool,
}

fn insert(root: &mut Node, key: &'static Key) {
    let mut cur = root;
    for seg in key.path.split('.') {
        let (name, arr) = match seg.strip_suffix("[]") {
            Some(n) => (n, true),
            None => (seg, false),
        };
        cur = if name == "*" {
            cur.wildcard.get_or_insert_with(Default::default)
        } else {
            cur.children.entry(name.to_string()).or_default()
        };
        if arr {
            cur.array = true;
        }
    }
    cur.key = Some(key);
}

fn lit_json(l: &Lit) -> Option<J> {
    Some(match l {
        Lit::None => return None,
        Lit::Bool(b) => J::Bool(*b),
        Lit::Int(i) => J::Int(*i),
        Lit::Float(f) => J::Num(*f),
        Lit::Str(s) => J::Str((*s).to_string()),
        Lit::StrList(v) => J::Arr(v.iter().map(|s| J::Str((*s).to_string())).collect()),
    })
}

fn leaf(k: &Key) -> Vec<(String, J)> {
    let mut o: Vec<(String, J)> = Vec::new();
    let t = |s: &str| ("type".to_string(), J::Str(s.into()));
    match k.kind {
        Kind::Bool => o.push(t("boolean")),
        Kind::Int => o.push(t("integer")),
        Kind::Float => o.push(t("number")),
        Kind::Str => o.push(t("string")),
        Kind::Enum(v) => {
            o.push(t("string"));
            o.push(("enum".into(), J::Arr(v.iter().map(|s| J::Str((*s).into())).collect())));
        }
        Kind::StrList => {
            o.push(t("array"));
            o.push(("items".into(), J::Obj(vec![t("string")])));
        }
        Kind::StrOrList => {
            o.push((
                "anyOf".into(),
                J::Arr(vec![
                    J::Obj(vec![t("string")]),
                    J::Obj(vec![t("array"), ("items".into(), J::Obj(vec![t("string")]))]),
                ]),
            ));
        }
        Kind::Color => {
            o.push(t("string"));
            o.push(("pattern".into(), J::Str("^#?([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$".into())));
        }
        Kind::ColorList => {
            o.push(t("array"));
            o.push((
                "items".into(),
                J::Obj(vec![t("string"), ("pattern".into(), J::Str("^#?([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$".into()))]),
            ));
            o.push(("minItems".into(), J::Int(16)));
            o.push(("maxItems".into(), J::Int(16)));
        }
        Kind::Any => {}
    }
    if matches!(k.kind, Kind::Int | Kind::Float) {
        if let Some(m) = k.min {
            o.push(("minimum".into(), J::Num(m)));
        }
        if let Some(m) = k.max {
            o.push(("maximum".into(), J::Num(m)));
        }
    }
    o.push(("description".into(), J::Str(k.description.into())));
    if let Some(d) = lit_json(&k.default) {
        o.push(("default".into(), d));
    }
    o.push(("x-category".into(), J::Str(k.category.title().into())));
    o
}

fn node_json(n: &Node) -> J {
    let inner = if n.children.is_empty() && n.wildcard.is_none() {
        match n.key {
            Some(k) => {
                let mut l = leaf(k);
                if n.array && matches!(k.kind, Kind::Any) {
                    // `tab[]`: array of free tables.
                    l.retain(|(a, _)| a != "type");
                    return J::Obj(vec![
                        ("type".into(), J::Str("array".into())),
                        ("items".into(), J::Obj(vec![("type".into(), J::Str("object".into()))])),
                        ("description".into(), J::Str(k.description.into())),
                    ]);
                }
                J::Obj(l)
            }
            None => J::Obj(vec![]),
        }
    } else {
        let mut o: Vec<(String, J)> = vec![("type".into(), J::Str("object".into()))];
        let mut props = Vec::new();
        let mut required = Vec::new();
        for (name, c) in &n.children {
            props.push((name.clone(), node_json(c)));
            if c.key.is_some_and(|k| k.required) {
                required.push(J::Str(name.clone()));
            }
        }
        if !props.is_empty() {
            o.push(("properties".into(), J::Obj(props)));
        }
        if let Some(w) = &n.wildcard {
            o.push(("additionalProperties".into(), node_json(w)));
        } else {
            o.push(("additionalProperties".into(), J::Bool(false)));
        }
        if !required.is_empty() {
            o.push(("required".into(), J::Arr(required)));
        }
        // Sub-tables with required keys (themes, menu entries).
        if let Some(w) = &n.wildcard {
            let _ = w;
        }
        J::Obj(o)
    };
    if n.array {
        // The required keys of an array object are carried by the inner object.
        J::Obj(vec![("type".into(), J::Str("array".into())), ("items".into(), inner)])
    } else {
        inner
    }
}

/// Add `required` to every object whose children are `required` (called by `node_json`
/// through the keys; here, objects with no key of their own).
fn tree() -> Node {
    let mut root = Node::default();
    for k in KEYS {
        insert(&mut root, k);
    }
    root
}

/// JSON Schema of the configuration, indented by two spaces.
pub fn json_schema() -> String {
    let root = tree();
    let mut obj = match node_json(&root) {
        J::Obj(o) => o,
        _ => unreachable!(),
    };
    let mut head = vec![
        ("$schema".to_string(), J::Str("https://json-schema.org/draft/2020-12/schema".into())),
        ("title".to_string(), J::Str("termira configuration".into())),
        ("description".to_string(), J::Str("Generated from the key descriptor of termira-config (see docs/SCHEMA.md). Do not edit.".into())),
    ];
    head.append(&mut obj);
    let mut s = String::new();
    J::Obj(head).write(&mut s, 0);
    s.push('\n');
    s
}

#[cfg(test)]
pub(super) fn esc_for_test(s: &str) -> String {
    esc(s)
}
