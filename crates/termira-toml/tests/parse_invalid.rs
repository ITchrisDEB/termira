//! Invalid texts: exact line and a useful message. When the `toml` crate
//! (which follows TOML 1.1) also refuses, that is checked.
mod common;
use common::check_invalid;

macro_rules! invalid {
    ($($name:ident: $src:expr, $line:expr, $frag:expr;)*) => {$(
        #[test]
        fn $name() {
            check_invalid($src, $line, $frag);
            assert!($src.parse::<toml::Table>().is_err(), "toml accepts it anyway");
        }
    )*};
}

/// Cases invalid in TOML 1.0 but tolerated by the `toml` crate (1.1).
macro_rules! invalid_10 {
    ($($name:ident: $src:expr, $line:expr, $frag:expr;)*) => {$(
        #[test]
        fn $name() { check_invalid($src, $line, $frag); }
    )*};
}

invalid! {
    missing_value: "a =\n", 1, "value expected";
    missing_value_eof: "a = ", 1, "value expected";
    missing_equals: "a 1\n", 1, "`=` expected";
    unquoted_string: "x = 1\na = hello\n", 2, "write \"hello\"";
    capital_true: "a = True\n", 1, "write true";
    capital_false: "a = FALSE\n", 1, "write false";
    dup_key: "a = 1\nb = 2\na = 3\n", 3, "already defined";
    dup_key_dotted: "a.b = 1\na.b = 2\n", 2, "already defined";
    dup_table: "[a]\n[a]\n", 2, "redefined";
    dotted_then_header: "[t]\na.b = 1\n[t.a]\n", 3, "dotted keys";
    header_then_dotted: "[a.b.c]\nz = 9\n[a]\nb.c.t = 1\n", 4, "dotted keys";
    inline_then_extend: "a = {}\n[a.b]\n", 2, "frozen";
    inline_dotted_extend: "a = {x = 1}\na.y = 2\n", 2, "dotted keys";
    aot_on_static_array: "a = [1]\n[[a]]\n", 2, "static";
    aot_on_empty_array: "a = []\n[[a]]\n", 2, "static";
    aot_on_inline_tables: "a = [{x = 1}]\n[[a]]\n", 2, "static";
    table_over_aot: "[[a]]\n[a]\n", 2, "already defined";
    aot_over_table: "[a]\n[[a]]\n", 2, "already exists";
    scalar_then_table: "a = 1\n[a]\n", 2, "already defined";
    scalar_then_dotted: "a = 1\na.b = 2\n", 2, "not a table";
    scalar_then_sub_header: "a = 1\n[a.b]\n", 2, "not a table";
    unterminated_string: "a = \"abc\n", 1, "newline";
    unterminated_string_eof: "a = \"abc", 1, "unterminated";
    unterminated_literal: "a = 'abc\n", 1, "newline";
    unterminated_ml: "a = \"\"\"abc\n", 1, "unterminated";
    unterminated_ml_literal: "a = '''abc\n", 1, "unterminated";
    bad_escape: "a = \"x\\qy\"\n", 1, "invalid escape sequence";
    surrogate_escape: "a = \"\\uD800\"\n", 1, "scalar value";
    short_unicode: "a = \"\\u12\"\n", 1, "4 hexadecimal digits";
    short_unicode8: "a = \"\\U0001F6\"\n", 1, "8 hexadecimal digits";
    too_big_unicode: "a = \"\\U00110000\"\n", 1, "scalar value";
    control_in_string: "a = \"x\u{1}y\"\n", 1, "control";
    del_in_string: "a = \"x\u{7f}y\"\n", 1, "control";
    control_in_comment: "a = 1 # x\u{1}\n", 1, "comment";
    control_in_literal: "a = 'x\u{2}'\n", 1, "control";
    bare_cr: "a = 1\rb = 2\n", 1, "carriage return";
    ml_too_many_quotes: "a = \"\"\"x\"\"\"\"\"\"\n", 1, "too many consecutive quotes";
    leading_zero: "a = 01\n", 1, "leading zeros";
    leading_zero_neg: "a = -007\n", 1, "leading zeros";
    double_underscore: "a = 1__0\n", 1, "invalid value";
    trailing_underscore: "a = 1_\n", 1, "invalid value";
    leading_underscore: "a = _1\n", 1, "invalid value";
    int_overflow: "a = 9223372036854775808\n", 1, "out of range";
    int_underflow: "a = -9223372036854775809\n", 1, "out of range";
    hex_overflow: "a = 0xFFFFFFFFFFFFFFFF\n", 1, "out of range";
    plus_hex: "a = +0x1\n", 1, "sign";
    bad_hex: "a = 0xZZ\n", 1, "invalid integer";
    bad_octal: "a = 0o89\n", 1, "invalid integer";
    bad_binary: "a = 0b102\n", 1, "invalid integer";
    float_no_frac: "a = 1.\n", 1, "digits expected";
    float_no_int: "a = .5\n", 1, "invalid value";
    float_dot_exp: "a = 1.e3\n", 1, "digits expected";
    float_bad_exp: "a = 1e\n", 1, "exponent";
    float_underscore_dot: "a = 1_.5\n", 1, "invalid value";
    trailing_garbage_number: "a = 12x\n", 1, "invalid value";
    capital_inf: "a = Inf\n", 1, "unrecognized value";
    bad_month: "a = 1979-13-01\n", 1, "invalid month";
    bad_day: "a = 1979-05-32\n", 1, "invalid day";
    feb_30: "a = 2000-02-30\n", 1, "invalid day";
    feb_29_non_leap: "a = 2023-02-29\n", 1, "invalid day";
    feb_29_1900: "a = 1900-02-29\n", 1, "invalid day";
    bad_hour: "a = 1979-05-27T24:00:00\n", 1, "invalid hour";
    bad_minute: "a = 07:60:00\n", 1, "invalid minute";
    bad_offset: "a = 1979-05-27T07:32:00+0930\n", 1, "offset";
    bad_separator: "a = 1979-05-27X07:32:00\n", 1, "separator";
    array_unterminated: "a = [1, 2\n", 1, "unterminated";
    array_missing_comma: "a = [1 2]\n", 1, "`,` or `]`";
    array_double_comma: "a = [1,,2]\n", 1, "unexpected character";
    array_leading_comma: "a = [,1]\n", 1, "unexpected character";
    inline_unterminated: "a = {x = 1\n", 1, "newline";
    inline_unterminated_eof: "a = {x = 1", 1, "unterminated";
    inline_dup_key: "a = {x = 1, x = 2}\n", 1, "already defined";
    inline_missing_value: "a = {x = }\n", 1, "unexpected character";
    header_unterminated: "[a\n", 1, "`]` expected";
    header_empty: "[]\n", 1, "key expected";
    aot_space_open: "[ [a]]\n", 1, "key expected";
    aot_close_mismatch: "[[a]\n", 1, "`]]` expected";
    header_trailing: "[a] b\n", 1, "unexpected text";
    empty_key: "= 1\n", 1, "key expected";
    empty_dotted_part: "a..b = 1\n", 1, "key expected";
    trailing_dot_key: "a. = 1\n", 1, "key expected";
    two_on_one_line: "a = 1 b = 2\n", 1, "unexpected text";
    multiline_key: "\"\"\"a\"\"\" = 1\n", 1, "multiline";
    spaced_key: "my key = 1\n", 1, "\"my key\"";
    bad_char_value: "a = @\n", 1, "unexpected character";
    garbage_line: "???\n", 1, "key expected";
    error_on_third_line: "a = 1\nb = 2\nc = ?\n", 3, "unexpected character";
}

invalid_10! {
    time_without_seconds: "a = 07:32\n", 1, "invalid date-time";
    inline_trailing_comma: "a = {x = 1,}\n", 1, "trailing comma";
    inline_newline: "a = {x = 1,\ny = 2}\n", 1, "newline";
    inline_missing_comma: "a = {x = 1 y = 2}\n", 1, "`,` or `}`";
}

#[test]
fn too_deep_nesting_is_an_error_not_a_crash() {
    let n = 5000;
    let src = format!("a = {}1{}\n", "[".repeat(n), "]".repeat(n));
    let e = termira_toml::parse(&src).unwrap_err();
    assert!(e.message.contains("too deep"), "{e}");
}

#[test]
fn error_display_has_snippet_caret_expected_and_suggestion() {
    let e = termira_toml::parse("ok = 1\nname = hello\n").unwrap_err();
    let s = e.to_string();
    assert!(s.contains("line 2, column 8"), "{s}");
    assert!(s.contains("name = hello"), "{s}");
    assert!(s.contains('^'), "{s}");
    assert!(s.contains("expected:"), "{s}");
    assert!(s.contains("suggestion: write \"hello\""), "{s}");
    assert_eq!((e.line, e.column), (2, 8));
}

#[test]
fn column_counts_characters_not_bytes() {
    let e = termira_toml::parse("\"é\" = ?\n").unwrap_err();
    assert_eq!((e.line, e.column), (1, 7));
}

#[test]
fn caret_aligned_under_error() {
    let e = termira_toml::parse("a = 12x\n").unwrap_err();
    let s = e.to_string();
    let lines: Vec<&str> = s.lines().collect();
    let code = lines.iter().find(|l| l.contains("a = 12x")).unwrap();
    let caret = lines.iter().find(|l| l.trim_end().ends_with('^')).unwrap();
    assert_eq!(caret.find('^').unwrap(), code.find("12x").unwrap());
}
