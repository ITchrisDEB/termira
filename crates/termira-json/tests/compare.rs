//! Systematic comparison with `serde_json` (dev-dependency only).

use termira_json::{parse, to_string, to_string_pretty, Number, Value};

/// Converts a `serde_json` value into our model.
fn from_serde(v: &serde_json::Value) -> Value {
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Value::Number(Number::PosInt(u))
            } else if let Some(i) = n.as_i64() {
                Value::Number(Number::NegInt(i))
            } else {
                Value::Number(Number::Float(n.as_f64().unwrap()))
            }
        }
        serde_json::Value::String(s) => Value::String(s.clone()),
        serde_json::Value::Array(a) => Value::Array(a.iter().map(from_serde).collect()),
        serde_json::Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), from_serde(v))).collect()),
    }
}

/// Structural equality where floats compare by value (the text may differ).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64() && x.is_float() == y.is_float(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// Source whose text contains a float or an integer too large (text rendering is library-specific).
fn float_like(src: &str) -> bool {
    !src.contains('"')
        && (src.contains(['.', 'e', 'E'])
            || src.trim().parse::<u64>().is_err() && src.trim().parse::<i64>().is_err() && src.trim().len() >= 19)
}

const VALID: &[&str] = &[
    "null", "true", "false", "0", "-0", "1", "-1", "123456789", "-123456789", "0.5", "-0.5", "1.0", "1e3", "1E3",
    "1e+3", "1e-3", "1.5e10", "-1.5E-10", "0e0", "0.0e0", "18446744073709551615", "18446744073709551616",
    "-9223372036854775808", "-9223372036854775809", "9223372036854775807", "1e308", "1e-400", "2.2250738585072014e-308",
    "1.7976931348623157e308", "123456789012345678901234567890", "0.1", "3.141592653589793", "4.9e-324",
    "\"\"", "\"a\"", "\"hello world\"", "\"\\\"\"", "\"\\\\\"", "\"\\/\"", "\"\\b\\f\\n\\r\\t\"", "\"\\u0041\"",
    "\"\\u00e9\"", "\"\\u20AC\"", "\"\\ud83d\\ude00\"", "\"\\uD83D\\uDE00\"", "\"\\u0000\"", "\"\\u001f\"",
    "\"é\"", "\"日本語\"", "\"😀\"", "\"\u{7f}\"", "\"\u{2028}\u{2029}\"", "\"\\uffff\"", "\"\\ufffe\"",
    "\"a\\u0062c\"", "\"tab\\there\"", "[]", "[ ]", "[1]", "[1,2,3]", "[ 1 , 2 , 3 ]", "[[]]", "[[],[]]",
    "[[[[[[1]]]]]]", "[null,true,false]", "[\"a\",1,null]", "[1.5,-2,3e2]", "{}", "{ }", "{\"a\":1}",
    "{\"a\":1,\"b\":2}", "{\"b\":2,\"a\":1}", "{\"a\":{\"b\":{\"c\":[1,2,{\"d\":null}]}}}", "{\"\":1}",
    "{\"a\":1,\"a\":2}", "{\"é\":\"è\"}", "{\"a b\":\"c d\"}", "{\"\\u0061\":1}", "  1  ", "\t\n\r 1 \t\n\r",
    "\n[\n1\n,\n2\n]\n", "{\"a\"\n:\n1\n}", "[{\"a\":[]},{\"b\":{}}]", "[0,-0,0.0,-0.0]", "[1e1,1E1,1e+1,1e-1]",
    "{\"k\":[true,false,null,1,\"s\",{},[]]}", "\"\\u00e9\\u00e8\\u00ea\"", "[\"\\ud800\\udc00\"]", "[\"\\udbff\\udfff\"]",
    "{\"emoji\":\"\\ud83d\\ude00 ok\"}", "[-1,-10,-100]", "[10,100,1000]", "[0.0001,0.00001]", "1.0e0",
];

const INVALID: &[&str] = &[
    "", " ", "\n", "nul", "nulll", "tru", "True", "NULL", "falsy", "nan", "NaN", "Infinity", "-Infinity", "undefined",
    "01", "-01", "00", "+1", ".5", "5.", "-", "-.5", "1e", "1e+", "1.e3", "1ee3", "0x10", "1_000", "1 2", "1,2",
    "\"", "\"abc", "\"a\nb\"", "\"a\tb\"", "\"\\q\"", "\"\\x41\"", "\"\\u12\"", "\"\\u12G4\"", "\"\\ud800\"",
    "\"\\udc00\"", "\"\\ud800\\u0041\"", "\"\\ud800x\"", "\"\\udc00\\ud800\"", "'a'", "[", "]", "[1", "[1,", "[1,]",
    "[,1]", "[1 2]", "[1,,2]", "[1;2]", "{", "}", "{\"a\"", "{\"a\":", "{\"a\":1", "{\"a\":1,", "{\"a\":1,}",
    "{,}", "{\"a\" 1}", "{a:1}", "{'a':1}", "{1:2}", "{\"a\":1 \"b\":2}", "{\"a\"::1}", "[1] x", "{} {}", "[]]",
    "// c\n1", "/* c */ 1", "[1 /* c */]", "\u{feff}1", "\u{a0}1", "\u{b}1", "[\"a\" \"b\"]", "{\"a\":}", "[1,2",
    "\"\\", "\"\\u", "\"\\ud83d\\", "0.", "-a", "[tru]", "[nul]", "{\"a\":tru}", "1.5.5", "--1", "\"\u{1}\"",
    "\"\u{1f}\"",
];

#[test]
fn valid_inputs_match_serde() {
    for src in VALID {
        let theirs: serde_json::Value = serde_json::from_str(src).unwrap_or_else(|e| panic!("serde rejects {src:?}: {e}"));
        let ours = parse(src).unwrap_or_else(|e| panic!("we reject {src:?}: {e}"));
        let expected = from_serde(&theirs);
        assert!(same(&ours, &expected), "difference for {src:?}: {ours:?} vs {expected:?}");
    }
}

#[test]
fn invalid_inputs_rejected_like_serde() {
    for src in INVALID {
        let theirs = serde_json::from_str::<serde_json::Value>(src);
        let ours = parse(src);
        assert!(theirs.is_err(), "serde accepts {src:?} (bad test case)");
        assert!(ours.is_err(), "we accept {src:?}");
    }
}

#[test]
fn case_count_is_at_least_100() {
    assert!(VALID.len() + INVALID.len() >= 100, "{}", VALID.len() + INVALID.len());
}

#[test]
fn compact_serialization_matches_serde_for_non_float() {
    for src in VALID {
        let theirs: serde_json::Value = serde_json::from_str(src).unwrap();
        let ours = parse(src).unwrap();
        let t = serde_json::to_string(&theirs).unwrap();
        let o = to_string(&ours);
        if float_like(src) {
            // Floats: the textual form may differ, the value does not.
            assert!(same(&parse(&o).unwrap(), &parse(&t).unwrap()), "{src:?}: {o} vs {t}");
        } else {
            assert_eq!(o, t, "source {src:?}");
        }
    }
}

#[test]
fn pretty_serialization_matches_serde() {
    for src in VALID {
        if float_like(src) {
            continue;
        }
        let theirs: serde_json::Value = serde_json::from_str(src).unwrap();
        let ours = parse(src).unwrap();
        assert_eq!(to_string_pretty(&ours), serde_json::to_string_pretty(&theirs).unwrap(), "source {src:?}");
    }
}

#[test]
fn roundtrip_through_text_is_identity() {
    for src in VALID {
        let v = parse(src).unwrap();
        assert!(same(&parse(&to_string(&v)).unwrap(), &v), "{src:?}");
        assert!(same(&parse(&to_string_pretty(&v)).unwrap(), &v), "{src:?}");
    }
}

#[test]
fn ascii_output_is_ascii_and_roundtrips() {
    for src in ["\"é\"", "\"😀\"", "\"日本語\"", "{\"é\":\"😀\"}", "[\"a\\u0001\"]"] {
        let v = parse(src).unwrap();
        let s = termira_json::to_string_ascii(&v);
        assert!(s.is_ascii(), "{s}");
        assert_eq!(parse(&s).unwrap(), v);
    }
}

/// Minimal pseudo-random generator (xorshift) for varied documents.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn gen_string(r: &mut Rng) -> String {
    const POOL: &[char] = &['a', 'Z', '0', ' ', '"', '\\', '/', '\n', '\t', '\u{1}', 'é', '日', '😀', '\u{7f}', '\u{2028}'];
    (0..r.next() % 8).map(|_| POOL[(r.next() % POOL.len() as u64) as usize]).collect()
}

fn gen_value(r: &mut Rng, depth: u32) -> serde_json::Value {
    use serde_json::Value as S;
    match r.next() % if depth > 3 { 5 } else { 7 } {
        0 => S::Null,
        1 => S::Bool(r.next() & 1 == 0),
        2 => S::from(r.next()),
        3 => S::from(r.next() as i64),
        4 => S::String(gen_string(r)),
        5 => S::Array((0..r.next() % 4).map(|_| gen_value(r, depth + 1)).collect()),
        _ => S::Object((0..r.next() % 4).map(|_| (gen_string(r), gen_value(r, depth + 1))).collect()),
    }
}

#[test]
fn random_documents_agree_with_serde() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for i in 0..500 {
        let doc = gen_value(&mut r, 0);
        let compact = serde_json::to_string(&doc).unwrap();
        let pretty = serde_json::to_string_pretty(&doc).unwrap();
        let ours = parse(&compact).unwrap_or_else(|e| panic!("#{i} {compact}: {e}"));
        assert!(same(&ours, &from_serde(&doc)), "#{i} {compact}");
        assert_eq!(to_string(&ours), compact, "#{i}");
        assert_eq!(to_string_pretty(&ours), pretty, "#{i}");
        assert_eq!(parse(&pretty).unwrap(), ours, "#{i}");
    }
}
