//! Precise errors, depth, conversions.

use std::collections::BTreeMap;

use termira_json::{parse, parse_bytes, parse_with, ErrorKind, FromJson, Options, ToJson, Value};

fn kind(src: &str) -> (ErrorKind, usize, usize) {
    let e = parse(src).unwrap_err();
    (e.kind, e.line, e.column)
}

#[test]
fn error_positions() {
    assert_eq!(kind(""), (ErrorKind::UnexpectedEof, 1, 1));
    assert_eq!(kind("[1,\n 2,\n x]"), (ErrorKind::UnexpectedChar, 3, 2));
    assert_eq!(kind("[1,]"), (ErrorKind::TrailingComma, 1, 4));
    assert_eq!(kind("{\"a\":1,}"), (ErrorKind::TrailingComma, 1, 8));
    assert_eq!(kind("{1:2}"), (ErrorKind::ExpectedKey, 1, 2));
    assert_eq!(kind("{\"a\" 1}"), (ErrorKind::ExpectedColon, 1, 6));
    assert_eq!(kind("[1 2]"), (ErrorKind::ExpectedCommaOrEnd, 1, 4));
    assert_eq!(kind("1 x"), (ErrorKind::TrailingCharacters, 1, 3));
    assert_eq!(kind("01"), (ErrorKind::InvalidNumber, 1, 2));
    assert_eq!(kind("1."), (ErrorKind::UnexpectedEof, 1, 3));
    assert_eq!(kind("\"a\\q\""), (ErrorKind::InvalidEscape, 1, 3));
    assert_eq!(kind("\"\\u12x4\""), (ErrorKind::InvalidUnicodeEscape, 1, 6));
    assert_eq!(kind("\"\\ud800\""), (ErrorKind::LoneSurrogate, 1, 2));
    assert_eq!(kind("\"a\u{1}\""), (ErrorKind::ControlCharacter, 1, 3));
    assert_eq!(kind("tru"), (ErrorKind::UnexpectedEof, 1, 4));
    assert_eq!(kind("trux"), (ErrorKind::InvalidLiteral, 1, 4));
    assert_eq!(kind("1e999"), (ErrorKind::NumberOutOfRange, 1, 1));
}

#[test]
fn columns_count_characters_not_bytes() {
    assert_eq!(kind("[\"é日\", x]"), (ErrorKind::UnexpectedChar, 1, 8));
}

#[test]
fn error_message_is_readable() {
    let e = parse("[1,\n?]").unwrap_err();
    assert_eq!(e.to_string(), "unexpected character at line 2, column 1 (byte 4)");
}

#[test]
fn depth_limit() {
    let ok = format!("{}1{}", "[".repeat(128), "]".repeat(128));
    assert!(parse(&ok).is_ok());
    let deep = format!("{}1{}", "[".repeat(129), "]".repeat(129));
    assert_eq!(parse(&deep).unwrap_err().kind, ErrorKind::DepthLimit);
    let huge = "[".repeat(1_000_000);
    assert_eq!(parse(&huge).unwrap_err().kind, ErrorKind::DepthLimit);
    let obj = format!("{}1{}", "{\"a\":".repeat(10), "}".repeat(10));
    let o = Options { max_depth: 9, ..Options::default() };
    assert_eq!(parse_with(&obj, o).unwrap_err().kind, ErrorKind::DepthLimit);
    assert!(parse_with(&obj, Options { max_depth: 10, ..o }).is_ok());
}

#[test]
fn input_size_limit() {
    let o = Options { max_input: 4, ..Options::default() };
    assert_eq!(parse_with("[1,2,3]", o).unwrap_err().kind, ErrorKind::InputTooLarge);
    assert!(parse_with("[1]", o).is_ok());
}

#[test]
fn invalid_utf8_bytes() {
    let e = parse_bytes(b"[\"a\xff\"]").unwrap_err();
    assert_eq!(e.kind, ErrorKind::InvalidUtf8);
    assert_eq!(e.offset, 3);
    assert!(parse_bytes("[\"é\"]".as_bytes()).is_ok());
}

#[test]
fn duplicate_keys_last_wins() {
    assert_eq!(parse("{\"a\":1,\"a\":2}").unwrap()["a"].as_u64(), Some(2));
}

#[test]
fn big_integers_fall_back_to_float() {
    assert!(parse("18446744073709551616").unwrap().as_u64().is_none());
    assert_eq!(parse("18446744073709551615").unwrap().as_u64(), Some(u64::MAX));
    assert_eq!(parse("-9223372036854775808").unwrap().as_i64(), Some(i64::MIN));
}

#[test]
fn index_and_accessors() {
    let v = parse("{\"a\":[10,{\"b\":\"x\"}]}").unwrap();
    assert_eq!(v["a"][0].as_i64(), Some(10));
    assert_eq!(v["a"][1]["b"].as_str(), Some("x"));
    assert!(v["zzz"]["y"][3].is_null());
}

#[derive(Debug, PartialEq)]
struct Sample {
    name: String,
    n: u16,
    tags: Vec<String>,
    note: Option<String>,
    extra: BTreeMap<String, i64>,
}

impl ToJson for Sample {
    fn to_json(&self) -> Value {
        Value::object([
            ("name", self.name.to_json()),
            ("n", self.n.to_json()),
            ("tags", self.tags.to_json()),
            ("note", self.note.to_json()),
            ("extra", self.extra.to_json()),
        ])
    }
}

impl FromJson for Sample {
    fn from_json(v: &Value) -> Result<Self, termira_json::ConvError> {
        Ok(Sample {
            name: v.field("name")?,
            n: v.field("n")?,
            tags: v.field_or("tags", vec![])?,
            note: v.field("note")?,
            extra: v.field_or("extra", BTreeMap::new())?,
        })
    }
}

#[test]
fn conversion_roundtrip() {
    let s = Sample { name: "x".into(), n: 7, tags: vec!["a".into()], note: None, extra: [("k".to_string(), -3)].into() };
    let text = termira_json::to_string(&s.to_json());
    assert_eq!(Sample::from_json(&parse(&text).unwrap()).unwrap(), s);
}

#[test]
fn conversion_errors_have_paths() {
    let e = Sample::from_json(&parse("{\"name\":\"x\",\"n\":1,\"tags\":[\"a\",2]}").unwrap()).unwrap_err();
    assert_eq!(e.to_string(), "tags[1]: string expected, found number");
    let e = Sample::from_json(&parse("{\"name\":\"x\"}").unwrap()).unwrap_err();
    assert_eq!(e.to_string(), "missing field \"n\"");
    let e = Sample::from_json(&parse("{\"name\":\"x\",\"n\":70000}").unwrap()).unwrap_err();
    assert_eq!(e.to_string(), "n: 70000 out of range for u16");
    let e = Sample::from_json(&parse("{\"name\":\"x\",\"n\":1,\"extra\":{\"k\":\"v\"}}").unwrap()).unwrap_err();
    assert_eq!(e.path, "extra.k");
    assert!(Sample::from_json(&parse("[]").unwrap()).is_err());
}

#[test]
fn non_finite_float_becomes_null() {
    assert_eq!(Value::from(f64::NAN), Value::Null);
    assert_eq!(Value::from(f64::INFINITY), Value::Null);
    assert_eq!(termira_json::to_string(&Value::from(1.5)), "1.5");
    assert_eq!(termira_json::to_string(&Value::from(1.0)), "1.0");
}
