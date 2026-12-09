//! Editing: only the targeted lines change, everything else stays identical.
mod common;
use common::{doc, BASE};
use termira_toml::{Document, Table, Value};

fn changed_lines(a: &str, b: &str) -> usize {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    x.iter().filter(|l| !y.contains(l)).count() + y.iter().filter(|l| !x.contains(l)).count()
}

#[test]
fn unmodified_document_is_identical() {
    assert_eq!(doc(BASE).to_string(), BASE);
}

#[test]
fn get_dotted_path() {
    let d = doc(BASE);
    assert_eq!(d.get("appearance.renderer").and_then(Value::as_str), Some("auto"));
    assert_eq!(d.get("appearance.padding").and_then(Value::as_float), Some(2.0));
    assert!(d.get("appearance.nope").is_none());
    assert!(d.contains("general"));
}

#[test]
fn get_quoted_path() {
    let d = doc("[a]\n\"b.c\" = 1\n");
    assert_eq!(d.get("a.\"b.c\"").and_then(Value::as_integer), Some(1));
}

#[test]
fn set_existing_keeps_trailing_comment() {
    let mut d = doc(BASE);
    d.set("appearance.renderer", "gpu").unwrap();
    assert_eq!(d.to_string(), BASE.replace("\"auto\"  # auto", "\"gpu\"   # auto"), "the comment keeps its column");
}

#[test]
fn set_root_key_keeps_comment_and_spacing() {
    let mut d = doc(BASE);
    d.set("default_profile", "x").unwrap();
    assert_eq!(d.to_string(), BASE.replace("\"default\"   # profile", "\"x\"         # profile"));
}

#[test]
fn set_changes_only_one_line() {
    let mut d = doc(BASE);
    d.set("appearance.padding", 4.5).unwrap();
    assert_eq!(changed_lines(BASE, d.as_str()), 2);
    assert!(d.as_str().contains("padding = 4.5\n"));
}

#[test]
fn set_new_key_goes_after_last_key_of_table() {
    let mut d = doc(BASE);
    d.set("appearance.scrollbar", "never").unwrap();
    assert_eq!(d.to_string(), BASE.replace("padding = 2.0\n", "padding = 2.0\nscrollbar = \"never\"\n"));
}

#[test]
fn set_new_key_with_comment() {
    let mut d = doc(BASE);
    d.set_with_comment("appearance.tab_bar", "auto", "auto | always | never").unwrap();
    assert!(d.as_str().contains("padding = 2.0\n# auto | always | never\ntab_bar = \"auto\"\n\n[general]"));
}

#[test]
fn multiline_comment_on_insert() {
    let mut d = doc("a = 1\n");
    d.set_with_comment("b", 2, "ligne 1\nligne 2").unwrap();
    assert_eq!(d.as_str(), "a = 1\n# ligne 1\n# ligne 2\nb = 2\n");
}

#[test]
fn set_new_root_key_after_last_root_key() {
    let mut d = doc(BASE);
    d.set("theme", "dark").unwrap();
    assert_eq!(d.to_string(), BASE.replace("# profile\n", "# profile\ntheme = \"dark\"\n"));
}

#[test]
fn set_new_table_appended_at_end() {
    let mut d = doc(BASE);
    d.set("broadcast.indicator", true).unwrap();
    assert_eq!(d.to_string(), format!("{BASE}\n[broadcast]\nindicator = true\n"));
}

#[test]
fn set_key_in_last_table_at_eof() {
    let mut d = doc(BASE);
    d.set("general.watch", true).unwrap();
    assert_eq!(d.to_string(), format!("{BASE}watch = true\n"));
}

#[test]
fn set_deep_new_path_creates_one_header() {
    let mut d = doc("a = 1\n");
    d.set("x.y.z", 3).unwrap();
    assert_eq!(d.as_str(), "a = 1\n\n[x.y]\nz = 3\n");
    assert_eq!(d.get("x.y.z").and_then(Value::as_integer), Some(3));
}

#[test]
fn set_on_empty_document() {
    let mut d = doc("");
    d.set("a", 1).unwrap();
    assert_eq!(d.as_str(), "a = 1\n");
}

#[test]
fn set_on_empty_document_with_table() {
    let mut d = doc("");
    d.set("t.a", 1).unwrap();
    assert_eq!(d.as_str(), "[t]\na = 1\n");
}

#[test]
fn set_without_trailing_newline() {
    let mut d = doc("a = 1");
    d.set("b", 2).unwrap();
    assert_eq!(d.as_str(), "a = 1\nb = 2\n");
}

#[test]
fn set_root_key_when_only_headers_goes_before_first_header() {
    let mut d = doc("# titre\n[t]\nx = 1\n");
    d.set("top", 1).unwrap();
    assert_eq!(d.as_str(), "top = 1\n\n# titre\n[t]\nx = 1\n");
    assert_eq!(d.get("top").and_then(Value::as_integer), Some(1));
}

#[test]
fn crlf_is_preserved_on_insert() {
    let mut d = doc("a = 1\r\n[t]\r\nb = 2\r\n");
    d.set("t.c", 3).unwrap();
    d.set("n.k", 1).unwrap();
    assert_eq!(d.as_str(), "a = 1\r\n[t]\r\nb = 2\r\nc = 3\r\n\r\n[n]\r\nk = 1\r\n");
}

#[test]
fn indentation_of_neighbours_is_reused() {
    let mut d = doc("[t]\n    a = 1\n");
    d.set("t.b", 2).unwrap();
    assert_eq!(d.as_str(), "[t]\n    a = 1\n    b = 2\n");
}

#[test]
fn set_same_value_is_identity() {
    let mut d = doc(BASE);
    d.set("appearance.renderer", "auto").unwrap();
    assert_eq!(d.to_string(), BASE);
}

#[test]
fn set_literal_string_style_kept() {
    let mut d = doc("a = 'x'  # c\n");
    d.set("a", "y").unwrap();
    assert_eq!(d.as_str(), "a = 'y'  # c\n");
    d.set("a", "it's").unwrap();
    assert_eq!(d.as_str(), "a = \"it's\" # c\n", "longer: one space left");
}

#[test]
fn set_changes_type() {
    let mut d = doc("a = 1 # n\n");
    d.set("a", "texte").unwrap();
    assert_eq!(d.as_str(), "a = \"texte\" # n\n");
    d.set("a", vec![1, 2]).unwrap();
    assert_eq!(d.as_str(), "a = [1, 2] # n\n");
}

#[test]
fn set_replaces_multiline_array_only() {
    let mut d = doc("a = [\n  1,\n  2,\n] # fin\nb = 1\n");
    d.set("a", 5).unwrap();
    assert_eq!(d.as_str(), "a = 5 # fin\nb = 1\n");
}

#[test]
fn set_replaces_multiline_string() {
    let mut d = doc("a = \"\"\"\nx\ny\"\"\"\nb = 1\n");
    d.set("a", "z").unwrap();
    assert_eq!(d.as_str(), "a = \"z\"\nb = 1\n");
}

#[test]
fn set_through_inline_table() {
    let mut d = doc("[t]\nx = { a = 1, b = 2 } # c\n");
    d.set("t.x.b", 5).unwrap();
    d.set("t.x.c", 6).unwrap();
    assert_eq!(d.as_str(), "[t]\nx = { a = 1, b = 5, c = 6 } # c\n");
}

#[test]
fn set_into_dotted_defined_table() {
    let mut d = doc("a.b = 1\nz = 0\n");
    d.set("a.c", 2).unwrap();
    assert_eq!(d.get("a.c").and_then(Value::as_integer), Some(2));
    assert!(d.as_str().contains("a.c = 2"));
}

#[test]
fn set_into_implicit_table_creates_header() {
    let mut d = doc("[a.b]\nx = 1\n");
    d.set("a.y", 2).unwrap();
    assert_eq!(d.as_str(), "[a.b]\nx = 1\n\n[a]\ny = 2\n");
}

#[test]
fn set_table_value_appends_section() {
    let mut d = doc("a = 1\n");
    let mut t = Table::new();
    t.insert("x", Value::from(1));
    t.insert("y", Value::from("b"));
    d.set("sec", Value::Table(t)).unwrap();
    assert_eq!(d.as_str(), "a = 1\n\n[sec]\nx = 1\ny = \"b\"\n");
}

#[test]
fn set_last_aot_element_key() {
    let mut d = doc("[[s]]\nn = 1\n[[s]]\nn = 2\n");
    d.set("s.n", 9).unwrap();
    assert_eq!(d.as_str(), "[[s]]\nn = 1\n[[s]]\nn = 9\n");
    d.set("s.extra", true).unwrap();
    assert_eq!(d.as_str(), "[[s]]\nn = 1\n[[s]]\nn = 9\nextra = true\n");
}

#[test]
fn set_scalar_through_scalar_fails_and_keeps_document() {
    let mut d = doc("a = 1\n");
    assert!(d.set("a.b", 2).is_err());
    assert_eq!(d.as_str(), "a = 1\n");
}

#[test]
fn set_over_table_fails() {
    let mut d = doc("[t]\nx = 1\n");
    let e = d.set("t", 1).unwrap_err();
    assert!(e.to_string().contains("table"), "{e}");
    assert_eq!(d.as_str(), "[t]\nx = 1\n");
}

#[test]
fn set_bad_path_fails() {
    let mut d = doc("a = 1\n");
    assert!(d.set("", 1).is_err());
    assert!(d.set("a..b", 1).is_err());
    assert!(d.set("a b", 1).is_err());
}

#[test]
fn set_key_needing_quotes() {
    let mut d = doc("[t]\n");
    d.set("t.\"a b\"", 1).unwrap();
    assert_eq!(d.as_str(), "[t]\n\"a b\" = 1\n");
    assert_eq!(d.get("t.\"a b\"").and_then(Value::as_integer), Some(1));
}

#[test]
fn remove_key_returns_old_value() {
    let mut d = doc(BASE);
    let old = d.remove("appearance.padding").unwrap();
    assert_eq!(old, Some(Value::Float(2.0)));
    assert_eq!(d.to_string(), BASE.replace("padding = 2.0\n", ""));
}

#[test]
fn remove_takes_attached_comment() {
    let mut d = doc(BASE);
    d.remove("appearance.renderer").unwrap();
    assert!(!d.as_str().contains("# rendering"));
    assert!(d.as_str().contains("[appearance]\npadding"));
}

#[test]
fn remove_keeps_detached_comment() {
    let mut d = doc("# titre\n\na = 1\nb = 2\n");
    d.remove("a").unwrap();
    assert_eq!(d.as_str(), "# titre\n\nb = 2\n");
}

#[test]
fn remove_missing_is_none() {
    let mut d = doc(BASE);
    assert_eq!(d.remove("appearance.nope").unwrap(), None);
    assert_eq!(d.to_string(), BASE);
}

#[test]
fn remove_table_with_subtables() {
    let mut d = doc("a = 1\n\n[t]\nx = 1\n[t.u]\ny = 2\n\n[z]\nk = 1\n");
    d.remove("t").unwrap();
    assert_eq!(d.as_str(), "a = 1\n\n\n[z]\nk = 1\n");
    assert!(d.get("t").is_none());
}

#[test]
fn remove_dotted_table() {
    let mut d = doc("a.b.c = 1\na.b.d = 2\ne = 3\n");
    d.remove("a.b").unwrap();
    assert_eq!(d.as_str(), "e = 3\n");
}

#[test]
fn remove_from_inline_table() {
    let mut d = doc("t = { a = 1, b = 2 }\n");
    d.remove("t.a").unwrap();
    assert_eq!(d.as_str(), "t = { b = 2 }\n");
}

#[test]
fn remove_whole_aot() {
    let mut d = doc("x = 1\n[[s]]\nn = 1\n[[s]]\nn = 2\n");
    d.remove("s").unwrap();
    assert_eq!(d.as_str(), "x = 1\n");
}

#[test]
fn ensure_table_creates_once() {
    let mut d = doc("a = 1\n");
    d.ensure_table("t.u").unwrap();
    assert_eq!(d.as_str(), "a = 1\n\n[t.u]\n");
    let before = d.to_string();
    d.ensure_table("t.u").unwrap();
    assert_eq!(d.to_string(), before);
}

#[test]
fn ensure_table_on_scalar_fails() {
    let mut d = doc("a = 1\n");
    assert!(d.ensure_table("a").is_err());
}

#[test]
fn push_table_adds_elements() {
    let mut d = doc("");
    d.push_table("rules").unwrap();
    d.set("rules.name", "a").unwrap();
    d.push_table("rules").unwrap();
    d.set("rules.name", "b").unwrap();
    assert_eq!(d.as_str(), "[[rules]]\nname = \"a\"\n\n[[rules]]\nname = \"b\"\n");
    let rules = d.get("rules").unwrap().as_array().unwrap();
    assert_eq!(rules.len(), 2);
}

#[test]
fn edits_are_validated_by_reparse() {
    let mut d = doc("[a]\nx = 1\n");
    d.set("a.y", 2).unwrap();
    let again = Document::parse(d.as_str()).unwrap();
    assert_eq!(again.value(), d.value());
}

#[test]
fn many_edits_keep_unrelated_text() {
    let mut d = doc(BASE);
    d.set("general.confirm_close", false).unwrap();
    d.set("appearance.padding", 3).unwrap();
    d.set_with_comment("session.restore", true, "restore").unwrap();
    d.remove("default_profile").unwrap();
    assert!(d.as_str().contains("# Config termira\n# second line\n"));
    assert!(d.as_str().contains("renderer = \"auto\"  # auto | gpu\n"));
    assert!(d.as_str().ends_with("[session]\n# restore\nrestore = true\n"));
    assert_eq!(d.get("general.confirm_close").and_then(Value::as_bool), Some(false));
}

#[test]
fn locate_gives_line_and_column() {
    let d = doc(BASE);
    assert_eq!(d.locate("appearance.renderer"), Some((8, 1)));
    assert_eq!(d.locate("appearance"), Some((6, 1)));
    assert_eq!(d.locate("nope"), None);
}

#[test]
fn display_matches_as_str() {
    let d = doc(BASE);
    assert_eq!(format!("{d}"), d.as_str());
}

#[test]
fn from_str_trait() {
    let d: Document = "a = 1\n".parse().unwrap();
    assert!(d.contains("a"));
}

#[test]
fn a_changed_value_keeps_the_end_of_line_comment_aligned() {
    let src = "[a]\nenabled        = true     # first\nmode           = \"ctrl\"   # second\nn = 1 # tight\n";
    let mut d = Document::parse(src).unwrap();
    d.set("a.enabled", false).unwrap();
    d.set("a.mode", "alternative").unwrap();
    d.set("a.n", 12345).unwrap();
    let out = d.to_string();
    let col = |l: &str| out.lines().find(|x| x.contains(l)).and_then(|x| x.find('#')).unwrap();
    assert_eq!(col("first"), src.lines().nth(1).unwrap().find('#').unwrap(), "{out}");
    assert!(out.contains("mode           = \"alternative\" # second"), "too long: one space left\n{out}");
    assert!(out.contains("n = 12345 # tight"), "{out}");
}
