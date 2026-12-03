//! Valid texts: compared with the `toml` crate, re-emitted identically,
//! stable serialization.
mod common;
use common::check_valid;

macro_rules! valid {
    ($($name:ident: $src:expr;)*) => {$(
        #[test]
        fn $name() { check_valid($src); }
    )*};
}

valid! {
    empty: "";
    only_newline: "\n";
    only_comment: "# nothing\n";
    comment_no_newline: "# nothing";
    simple_kv: "a = 1\n";
    no_trailing_newline: "a = 1";
    spaces_around: "a   =   1   \n";
    tabs_around: "a\t=\t1\t\n";
    comment_after_value: "a = 1 # c\n";
    comment_glued: "a = 1#c\n";
    bare_key_chars: "Az_09-x = 1\n";
    numeric_bare_key: "1234 = 1\n";
    quoted_key: "\"a b\" = 1\n";
    quoted_key_dot: "\"a.b\" = 1\n";
    literal_key: "'a\"b' = 1\n";
    empty_quoted_key: "\"\" = 1\n";
    dotted_key: "a.b.c = 1\n";
    dotted_key_spaces: "a . b . c = 1\n";
    dotted_key_mixed: "a.\"b.c\".d = 1\n";
    dotted_siblings: "a.b = 1\na.c = 2\n";
    key_named_true: "true = 1\n";
    key_named_inf: "inf = 1\nnan = 2\n";
    unicode_quoted_key: "\"héhé\" = 1\n";
    str_basic_escapes: "a = \"\\b\\t\\n\\f\\r\\\"\\\\\"\n";
    str_unicode4: "a = \"\\u00E9\\u4e2d\"\n";
    str_unicode8: "a = \"\\U0001F600\"\n";
    str_literal: "a = 'C:\\path\\x'\n";
    str_empty: "a = \"\"\nb = ''\n";
    str_tab_inside: "a = \"x\ty\"\n";
    str_hash_inside: "a = \"x # y\"\n";
    str_unicode_raw: "a = \"héllo ✓ 😀\"\n";
    ml_basic: "a = \"\"\"\nligne1\nligne2\"\"\"\n";
    ml_basic_inline: "a = \"\"\"x\"\"\"\n";
    ml_basic_continuation: "a = \"\"\"\\\n   un \\\n   deux\\\n\"\"\"\n";
    ml_basic_quote_end: "a = \"\"\"x\"\"\"\"\n";
    ml_basic_two_quotes_end: "a = \"\"\"x\"\"\"\"\"\n";
    ml_basic_inner_quotes: "a = \"\"\"a \"b\" \"\"c\"\"\"\"\n";
    ml_basic_crlf: "a = \"\"\"\r\nx\r\ny\"\"\"\r\n";
    ml_literal: "a = '''\nx\\n\n  y'''\n";
    ml_literal_quotes: "a = '''it's '' ok'''\n";
    ml_literal_empty: "a = ''''''\n";
    int_dec: "a = 42\nb = -17\nc = +5\nd = 0\n";
    int_underscore: "a = 1_000_000\n";
    int_hex: "a = 0xDEADBEEF\nb = 0xdead_beef\nc = 0x00ff\n";
    int_oct_bin: "a = 0o755\nb = 0b1101_0101\nc = 0b0\n";
    int_i64_max: "a = 9223372036854775807\n";
    int_i64_min: "a = -9223372036854775808\n";
    int_neg_zero: "a = -0\nb = +0\n";
    float_simple: "a = 3.14\nb = -0.01\nc = +1.0\n";
    float_exp: "a = 5e+22\nb = 1e06\nc = -2E-2\nd = 6.626e-34\n";
    float_underscore: "a = 224_617.445_991_228\n";
    float_special: "a = inf\nb = +inf\nc = -inf\nd = nan\ne = +nan\n";
    float_zero: "a = 0.0\nb = -0.0\nc = 0e0\n";
    bool_both: "a = true\nb = false\n";
    dt_offset_z: "a = 1979-05-27T07:32:00Z\n";
    dt_offset_plus: "a = 1979-05-27T07:32:00+09:30\n";
    dt_offset_minus: "a = 1979-05-27T00:32:00-07:00\n";
    dt_space: "a = 1979-05-27 07:32:00Z\n";
    dt_local: "a = 1979-05-27T07:32:00\n";
    dt_date: "a = 1979-05-27\n";
    dt_time: "a = 07:32:00\n";
    dt_frac: "a = 1979-05-27T00:32:00.999999-07:00\nb = 00:32:00.5\n";
    dt_leap_day: "a = 2000-02-29\nb = 2024-02-29\n";
    dt_in_array: "a = [1979-05-27, 07:32:00]\n";
    dt_date_then_comment: "a = 1979-05-27 # day\n";
    arr_empty: "a = []\n";
    arr_ints: "a = [1, 2, 3]\n";
    arr_mixed: "a = [1, \"deux\", 3.0, true, [1], {x = 1}]\n";
    arr_nested: "a = [[1, 2], [\"a\"]]\n";
    arr_trailing_comma: "a = [1, 2,]\n";
    arr_multiline: "a = [\n  1,\n  2,\n]\n";
    arr_comments: "a = [ # start\n  1, # one\n  # only\n  2\n  # end\n]\n";
    arr_newline_close: "a = [1\n]\n";
    arr_strings_with_commas: "a = [\"x,y\", 'z]']\n";
    arr_inline_tables: "a = [{x = 1}, {x = 2}]\n";
    inline_empty: "a = {}\n";
    inline_simple: "a = { x = 1, y = \"b\" }\n";
    inline_nested: "a = { b = { c = 1 } }\n";
    inline_dotted: "a = { b.c = 1, b.d = 2 }\n";
    inline_array: "a = { l = [1, 2] }\n";
    inline_tight: "a={x=1,y=2}\n";
    table_simple: "[a]\nb = 1\n";
    table_empty: "[a]\n";
    table_nested: "[a]\nx = 1\n[a.b]\ny = 2\n";
    table_super_after: "[a.b]\ny = 2\n[a]\nx = 1\n";
    table_header_spaces: "[ a . b ]\nx = 1\n";
    table_quoted: "[\"a b\".'c']\nx = 1\n";
    table_comment: "[a] # c\nx = 1\n";
    table_dotted_then_sub: "[fruit]\napple.color = \"red\"\n[fruit.apple.texture]\nsmooth = true\n";
    table_after_root_keys: "x = 1\n[a]\ny = 2\n";
    aot_simple: "[[a]]\nx = 1\n[[a]]\nx = 2\n";
    aot_nested: "[[a]]\nn = 1\n[[a.b]]\nm = 1\n[[a.b]]\nm = 2\n[[a]]\nn = 2\n";
    aot_subtable: "[[a]]\nn = 1\n[a.sub]\ns = 1\n[[a]]\nn = 2\n[a.sub]\ns = 2\n";
    aot_empty_element: "[[a]]\n[[a]]\n";
    aot_after_table: "[t]\nk = 1\n[[a]]\nx = 1\n";
    crlf_document: "a = 1\r\n[t]\r\nb = \"x\"\r\n";
    blank_lines_and_comments: "\n\n# c\n\na = 1\n\n\n# d\n[t]\n\nb = 2\n";
    leading_whitespace: "   a = 1\n  [t]\n  b = 2\n";
    kv_in_aot_and_dotted: "[[a]]\nb.c = 1\nb.d = 2\n";
    big_mixed: "title = \"T\"\n[owner]\nname = \"N\"\ndob = 1979-05-27T07:32:00-08:00\n[database]\nports = [8000, 8001]\ndata = [[\"d\", \"e\"], [1, 2]]\ntemp = { cpu = 79.5, case = 72.0 }\n[servers.alpha]\nip = \"10.0.0.1\"\n[servers.beta]\nip = \"10.0.0.2\"\n";
}

#[test]
fn bom_is_accepted_and_preserved() {
    let src = "\u{feff}a = 1\n";
    assert!(termira_toml::parse(src).is_ok());
    assert_eq!(termira_toml::Document::parse(src).unwrap().to_string(), src);
}

#[test]
fn dates_expose_fields() {
    let v = termira_toml::parse("a = 1979-05-27T07:32:00.25+09:30\n").unwrap();
    let d = v.get("a").unwrap().as_datetime().unwrap();
    assert_eq!(d.date.unwrap().month, 5);
    assert_eq!(d.time.unwrap().nanosecond, 250_000_000);
    assert_eq!(d.offset, Some(termira_toml::Offset::Custom(570)));
}

#[test]
fn deep_nesting_within_limit() {
    let n = 100;
    let src = format!("a = {}1{}\n", "[".repeat(n), "]".repeat(n));
    assert!(termira_toml::parse(&src).is_ok());
}

#[test]
fn integer_values_are_exact() {
    let v = termira_toml::parse("a = 0xff\nb = 0o17\nc = 0b101\nd = 1_0\n").unwrap();
    assert_eq!(v.get("a").unwrap().as_integer(), Some(255));
    assert_eq!(v.get("b").unwrap().as_integer(), Some(15));
    assert_eq!(v.get("c").unwrap().as_integer(), Some(5));
    assert_eq!(v.get("d").unwrap().as_integer(), Some(10));
}

#[test]
fn multiline_trim_rules() {
    let v = termira_toml::parse("a = \"\"\"\nx\"\"\"\nb = \"\"\"\\\n   y   \\\n  z\"\"\"\n").unwrap();
    assert_eq!(v.get("a").unwrap().as_str(), Some("x"));
    assert_eq!(v.get("b").unwrap().as_str(), Some("y   z"));
}

#[test]
fn crlf_in_multiline_is_preserved() {
    let v = termira_toml::parse("a = \"\"\"\r\nx\r\ny\"\"\"\r\n").unwrap();
    assert_eq!(v.get("a").unwrap().as_str(), Some("x\r\ny"));
}
