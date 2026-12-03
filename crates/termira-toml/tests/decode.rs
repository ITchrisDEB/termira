//! Decoding without serde: fields, defaults, unknown keys, error paths.
use std::collections::{BTreeMap, HashMap};
use termira_toml::{encode, from_str, toml_enum, toml_struct, Document, FromToml, LoadError, ToToml, Value};

#[derive(Debug, PartialEq, Clone)]
enum Mode {
    Auto,
    Dark,
    Light,
}
toml_enum!(Mode { Auto = "auto", Dark = "dark", Light = "light" });

#[derive(Debug, PartialEq, Clone)]
struct Profile {
    name: String,
    font_size: f64,
    theme: Option<String>,
    tabs: Vec<u8>,
}
toml_struct!(Profile { name: String, font_size: f64 = 12.0, theme: Option<String>, tabs: Vec<u8> = Vec::new() });

#[derive(Debug, PartialEq)]
struct Binding {
    key: String,
    action: String,
}
toml_struct!(Binding { key: String, action: String });

#[derive(Debug, PartialEq)]
struct Config {
    mode: Mode,
    profiles: BTreeMap<String, Profile>,
    keybindings: Vec<Binding>,
    limit: Option<u16>,
}
toml_struct!(Config { mode: Mode = Mode::Auto, profiles: BTreeMap<String, Profile> = BTreeMap::new(), keybindings: Vec<Binding> = Vec::new(), limit: Option<u16> });

const GOOD: &str = r#"
mode = "dark"
limit = 80

[profiles.default]
name = "default"
font_size = 11

[profiles.big]
name = "large"
font_size = 18.5
theme = "x"
tabs = [1, 2]

[[keybindings]]
key = "ctrl+t"
action = "new_tab"

[[keybindings]]
key = "ctrl+w"
action = "close"
"#;

fn decode_err(src: &str) -> termira_toml::DecodeError {
    match from_str::<Config>(src) {
        Err(LoadError::Decode(e)) => e,
        other => panic!("expected a decode error: {other:?}"),
    }
}

#[test]
fn decodes_full_config() {
    let c: Config = from_str(GOOD).unwrap();
    assert_eq!(c.mode, Mode::Dark);
    assert_eq!(c.limit, Some(80));
    assert_eq!(c.profiles["default"].font_size, 11.0);
    assert_eq!(c.profiles["big"].theme.as_deref(), Some("x"));
    assert_eq!(c.profiles["big"].tabs, vec![1, 2]);
    assert_eq!(c.keybindings.len(), 2);
    assert_eq!(c.keybindings[1].action, "close");
}

#[test]
fn defaults_apply_on_empty_document() {
    let c: Config = from_str("").unwrap();
    assert_eq!(c.mode, Mode::Auto);
    assert!(c.profiles.is_empty());
    assert_eq!(c.limit, None);
}

#[test]
fn default_values_for_missing_fields() {
    let c: Config = from_str("[profiles.p]\nname = \"n\"\n").unwrap();
    assert_eq!(c.profiles["p"].font_size, 12.0);
    assert_eq!(c.profiles["p"].theme, None);
}

#[test]
fn error_path_is_dotted() {
    let e = decode_err("[profiles.default]\nname = \"a\"\nfont_size = \"large\"\n");
    assert_eq!(e.path_string(), "profiles.default.font_size");
    assert!(e.to_string().starts_with("profiles.default.font_size: expected a number, found a string"), "{e}");
}

#[test]
fn error_path_has_array_index() {
    let e = decode_err("[[keybindings]]\nkey = \"a\"\naction = \"b\"\n[[keybindings]]\nkey = \"a\"\naction = 3\n");
    assert_eq!(e.path_string(), "keybindings[1].action");
}

#[test]
fn error_has_line_and_column() {
    let e = decode_err("mode = \"dark\"\n\n[profiles.default]\nname = \"a\"\nfont_size = true\n");
    assert_eq!(e.position, Some((5, 1)));
    assert!(e.to_string().contains("(line 5, column 1)"), "{e}");
}

#[test]
fn error_line_for_aot_element() {
    let e = decode_err("[[keybindings]]\nkey = \"a\"\naction = \"b\"\n\n[[keybindings]]\nkey = 1\naction = \"b\"\n");
    assert_eq!(e.position.map(|p| p.0), Some(6));
}

#[test]
fn unknown_key_is_rejected_with_suggestion() {
    let e = decode_err("[profiles.p]\nname = \"n\"\nfontsize = 3\n");
    assert_eq!(e.path_string(), "profiles.p.fontsize");
    assert!(e.message.contains("unknown key"), "{e}");
    assert!(e.to_string().contains("did you mean `font_size`?"), "{e}");
}

#[test]
fn unknown_key_at_root() {
    let e = decode_err("modee = \"dark\"\n");
    assert!(e.to_string().contains("`mode`"), "{e}");
}

#[test]
fn unknown_key_without_near_match_lists_known_keys() {
    let e = decode_err("zzzzzzzz = 1\n");
    assert!(e.to_string().contains("known keys: mode, profiles, keybindings, limit"), "{e}");
}

#[test]
fn missing_required_key() {
    let e = decode_err("[profiles.p]\nfont_size = 3\n");
    assert_eq!(e.path_string(), "profiles.p.name");
    assert!(e.message.contains("missing"));
}

#[test]
fn missing_key_suggests_near_typo() {
    let e = decode_err("[profiles.p]\nnam = \"x\"\n");
    assert!(e.to_string().contains("`nam` looks like `name`"), "{e}");
}

#[test]
fn wrong_type_for_table() {
    let e = decode_err("profiles = 3\n");
    assert!(e.to_string().contains("expected a table, found an integer"), "{e}");
}

#[test]
fn wrong_type_for_array() {
    let e = decode_err("keybindings = \"x\"\n");
    assert!(e.to_string().contains("expected an array"), "{e}");
}

#[test]
fn enum_rejects_unknown_with_suggestion() {
    let e = decode_err("mode = \"darck\"\n");
    assert!(e.to_string().contains("unknown value `darck`"), "{e}");
    assert!(e.to_string().contains("did you mean \"dark\"?"), "{e}");
    assert!(e.to_string().contains("allowed: auto, dark, light"), "{e}");
}

#[test]
fn enum_wrong_type() {
    let e = decode_err("mode = 1\n");
    assert!(e.to_string().contains("expected a string"), "{e}");
}

#[test]
fn integer_range_checked() {
    let e = decode_err("limit = 70000\n");
    assert!(e.to_string().contains("out of range for u16"), "{e}");
    let e = decode_err("limit = -1\n");
    assert!(e.to_string().contains("out of range for u16"), "{e}");
}

#[test]
fn integer_wrong_type() {
    let e = decode_err("limit = 1.5\n");
    assert!(e.to_string().contains("expected an integer, found a float"), "{e}");
}

#[test]
fn parse_error_is_reported_as_parse() {
    match from_str::<Config>("mode = \n") {
        Err(LoadError::Parse(e)) => assert_eq!(e.line, 1),
        other => panic!("{other:?}"),
    }
}

#[test]
fn primitive_impls() {
    let v = termira_toml::parse("a = true\nb = 3\nc = 2.5\nd = \"s\"\ne = [1, 2]\nf = 4\n").unwrap();
    assert!(bool::from_toml(v.get("a").unwrap()).unwrap());
    assert_eq!(i32::from_toml(v.get("b").unwrap()).unwrap(), 3);
    assert_eq!(f32::from_toml(v.get("c").unwrap()).unwrap(), 2.5);
    assert_eq!(String::from_toml(v.get("d").unwrap()).unwrap(), "s");
    assert_eq!(Vec::<i64>::from_toml(v.get("e").unwrap()).unwrap(), vec![1, 2]);
    assert_eq!(f64::from_toml(v.get("f").unwrap()).unwrap(), 4.0);
    assert!(u8::from_toml(&Value::Integer(300)).is_err());
    assert_eq!(i8::from_toml(&Value::Integer(-128)).unwrap(), -128);
}

#[test]
fn hashmap_and_vec_error_paths() {
    let v = termira_toml::parse("[m]\na = 1\nb = \"x\"\n").unwrap();
    let e = HashMap::<String, i64>::from_toml(v.get("m").unwrap()).unwrap_err();
    assert_eq!(e.path_string(), "b");
    let v = termira_toml::parse("l = [1, \"x\"]\n").unwrap();
    let e = Vec::<i64>::from_toml(v.get("l").unwrap()).unwrap_err();
    assert_eq!(e.path_string(), "[1]");
}

#[test]
fn encode_decode_roundtrip() {
    let c: Config = from_str(GOOD).unwrap();
    let text = encode(&c);
    let back: Config = from_str(&text).unwrap();
    assert_eq!(c, back);
}

#[test]
fn encode_skips_none_and_is_readable() {
    let p = Profile { name: "n".into(), font_size: 12.0, theme: None, tabs: vec![] };
    let out = encode(&p);
    assert_eq!(out, "name = \"n\"\nfont_size = 12.0\ntabs = []\n");
}

#[test]
fn f32_encodes_shortest() {
    assert_eq!(12.1f32.to_toml(), Value::Float(12.1));
}

#[test]
fn document_decode_adds_line() {
    let d = Document::parse("limit = \"x\"\n").unwrap();
    let e = d.decode::<Config>().unwrap_err();
    assert_eq!(e.position, Some((1, 1)));
}

#[test]
fn quoted_key_in_path_string() {
    let e = termira_toml::DecodeError::new("m").in_key("a b").in_key("p");
    assert_eq!(e.path_string(), "p.\"a b\"");
}

#[test]
fn option_roundtrips() {
    assert_eq!(Option::<i64>::from_toml(&Value::Integer(1)).unwrap(), Some(1));
    assert!(None::<i64>.is_absent());
    assert!(!Some(1i64).is_absent());
}
