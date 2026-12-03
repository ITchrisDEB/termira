//! Serializer: readable form and a faithful re-parse.
use termira_toml::{parse, to_string, Table, Value};

fn rt(src: &str) -> String {
    let v = parse(src).unwrap();
    let out = to_string(&v);
    assert_eq!(parse(&out).unwrap(), v, "data loss:\n{out}");
    out
}

#[test]
fn scalars_first_then_sections() {
    let out = rt("[a]\nb = 1\n[a.c]\nd = 2\n");
    assert_eq!(out, "[a]\nb = 1\n\n[a.c]\nd = 2\n");
}

#[test]
fn root_scalars_before_tables_even_if_declared_after() {
    let mut t = Table::new();
    let mut sub = Table::new();
    sub.insert("x", Value::from(1));
    t.insert("sub", Value::Table(sub));
    t.insert("top", Value::from(true));
    assert_eq!(to_string(&Value::Table(t)), "top = true\n\n[sub]\nx = 1\n");
}

#[test]
fn implicit_parent_has_no_header() {
    assert_eq!(rt("[a.b]\nx = 1\n"), "[a.b]\nx = 1\n");
}

#[test]
fn empty_table_keeps_header() {
    assert_eq!(rt("[a]\n"), "[a]\n");
}

#[test]
fn array_of_tables_form() {
    let out = rt("[[p]]\nn = 1\n[[p]]\nn = 2\n");
    assert_eq!(out, "[[p]]\nn = 1\n\n[[p]]\nn = 2\n");
}

#[test]
fn aot_with_subtable() {
    let out = rt("[[p]]\nn = 1\n[p.s]\nk = 2\n");
    assert_eq!(out, "[[p]]\nn = 1\n\n[p.s]\nk = 2\n");
}

#[test]
fn nested_aot() {
    rt("[[a]]\n[[a.b]]\nx = 1\n[[a.b]]\nx = 2\n[[a]]\n");
}

#[test]
fn quoted_keys() {
    let out = rt("\"a b\" = 1\n\"\" = 2\n'x.y' = 3\n");
    assert!(out.contains("\"a b\" = 1"), "{out}");
    assert!(out.contains("\"\" = 2"), "{out}");
    assert!(out.contains("\"x.y\" = 3"), "{out}");
}

#[test]
fn string_escapes_roundtrip() {
    rt("a = \"tab\\t quote\\\" back\\\\ nl\\n bell\\u0007 del\\u007f é 😀\"\n");
}

#[test]
fn multiline_string_is_written_multiline() {
    let out = rt("a = \"l1\\nl2\"\n");
    assert_eq!(out, "a = \"\"\"\nl1\nl2\"\"\"\n");
}

#[test]
fn multiline_string_with_quotes_roundtrips() {
    rt("a = \"x\\n\\\"\\\"\\\"y\\\"\\n\"\n");
}

#[test]
fn floats_keep_float_syntax() {
    let out = rt("a = 1.0\nb = 1e100\nc = -0.0\nd = 0.1\ne = 1e-7\n");
    assert!(out.contains("a = 1.0"), "{out}");
    assert!(out.contains("d = 0.1"), "{out}");
    for line in out.lines() {
        let v = line.split(" = ").nth(1).unwrap();
        assert!(v.contains('.') || v.contains('e'), "{line}");
    }
}

#[test]
fn special_floats() {
    let out = to_string(&parse("a = inf\nb = -inf\nc = nan\n").unwrap());
    assert_eq!(out, "a = inf\nb = -inf\nc = nan\n");
}

#[test]
fn datetimes_roundtrip() {
    rt("a = 1979-05-27T07:32:00.5+09:30\nb = 1979-05-27\nc = 07:32:00\nd = 1979-05-27T07:32:00Z\n");
}

#[test]
fn long_array_is_wrapped() {
    let items: Vec<String> = (0..30).map(|i| format!("\"element-{i}\"")).collect();
    let out = rt(&format!("a = [{}]\n", items.join(", ")));
    assert!(out.starts_with("a = [\n    \"element-0\",\n"), "{out}");
    assert!(out.ends_with("]\n"));
}

#[test]
fn short_array_stays_inline() {
    assert_eq!(rt("a = [1, 2, 3]\n"), "a = [1, 2, 3]\n");
}

#[test]
fn array_of_tables_in_mixed_array_is_inline() {
    let out = rt("a = [{x = 1}, 2]\n");
    assert_eq!(out, "a = [{ x = 1 }, 2]\n");
}

#[test]
fn inline_table_inside_array_of_scalars_array() {
    assert_eq!(rt("a = [[1, 2], [3]]\n"), "a = [[1, 2], [3]]\n");
}

#[test]
fn value_display_is_inline() {
    let v = parse("t = { a = 1, b = [1, 2] }\n").unwrap();
    assert_eq!(v.get("t").unwrap().to_string(), "{ a = 1, b = [1, 2] }");
}

#[test]
fn full_document_roundtrip() {
    let src = include_str!("../../termira-config/src/example.toml");
    let v = parse(src).unwrap();
    let out = to_string(&v);
    assert_eq!(parse(&out).unwrap(), v);
}

#[test]
fn empty_document() {
    assert_eq!(to_string(&parse("").unwrap()), "");
}
