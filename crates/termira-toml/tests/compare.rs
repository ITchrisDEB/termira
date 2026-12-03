//! Comparison with the `toml` crate on a realistic corpus, including
//! `crates/termira-config/src/example.toml`, and byte-for-byte re-emit.
mod common;
use common::{check_valid, doc};

const EXAMPLE: &str = include_str!("../../termira-config/src/example.toml");

const SPEC_EXAMPLE: &str = r#"# This is a TOML document.

title = "TOML Example"

[owner]
name = "Tom Preston-Werner"
dob = 1979-05-27T07:32:00-08:00

[database]
enabled = true
ports = [ 8000, 8001, 8002 ]
data = [ ["delta", "phi"], [3.14] ]
temp_targets = { cpu = 79.5, case = 72.0 }

[servers]

[servers.alpha]
ip = "10.0.0.1"
role = "frontend"

[servers.beta]
ip = "10.0.0.2"
role = "backend"
"#;

const PRODUCTS: &str = r#"[[products]]
name = "Hammer"
sku = 738594937

[[products]]  # empty list

[[products]]
name = "Nail"
sku = 284758393

color = "gray"

[[fruits]]
name = "apple"

[fruits.physical]
color = "red"
shape = "round"

[[fruits.varieties]]
name = "red delicious"

[[fruits.varieties]]
name = "granny smith"

[[fruits]]
name = "banana"

[[fruits.varieties]]
name = "plantain"
"#;

const STRINGS: &str = "
str1 = \"I'm a string. \\\"You can quote me\\\". Name\\tJos\\u00E9\\nLocation\\tSF.\"
str2 = \"\"\"
Roses are red
Violets are blue\"\"\"
str3 = \"\"\"
The quick brown \\


  fox jumps over \\
    the lazy dog.\"\"\"
winpath  = 'C:\\Users\\nodejs\\templates'
regex    = '<\\i\\c*\\s*>'
regex2 = '''I [dw]on't need \\d{2} apples'''
lines  = '''
The first newline is
trimmed in raw strings.
   All other whitespace
   is preserved.
'''
quotes = \"\"\"Here are two quotation marks: \"\". Simple enough.\"\"\"
";

const NUMBERS: &str = "
int1 = +99
int2 = 42
int3 = 0
int4 = -17
int5 = 1_000
hex1 = 0xDEADBEEF
hex2 = 0xdeadbeef
hex3 = 0xdead_beef
oct1 = 0o01234567
oct2 = 0o755
bin1 = 0b11010110
flt1 = +1.0
flt2 = 3.1415
flt3 = -0.01
flt4 = 5e+22
flt5 = 1e06
flt6 = -2E-2
flt7 = 6.626e-34
flt8 = 224_617.445_991_228
sf1 = inf
sf2 = +inf
sf3 = -inf
sf4 = nan
sf5 = +nan
sf6 = -nan
";

const DATES: &str = "
odt1 = 1979-05-27T07:32:00Z
odt2 = 1979-05-27T00:32:00-07:00
odt3 = 1979-05-27T00:32:00.999999-07:00
odt4 = 1979-05-27 07:32:00Z
ldt1 = 1979-05-27T07:32:00
ldt2 = 1979-05-27T00:32:00.999999
ld1 = 1979-05-27
lt1 = 07:32:00
lt2 = 00:32:00.999999
";

const KEYS: &str = r#"
key = "value"
bare_key = "value"
bare-key = "value"
1234 = "value"
"127.0.0.1" = "value"
"character encoding" = "value"
"ʎǝʞ" = "value"
'key2' = "value"
'quoted "value"' = "value"
name = "Orange"
physical.color = "orange"
physical.shape = "round"
site."google.com" = true
fruit.name = "banana"
fruit. color = "yellow"
fruit . flavor = "banana"
3.14159 = "pi"
"#;

const TERMINAL_CONFIG: &str = r##"
# terminal-like configuration
[window]
opacity = 0.95
decorations = "full"
dimensions = { columns = 120, lines = 40 }

[font]
size = 12.5
normal = { family = "JetBrains Mono", style = "Regular" }

[colors.primary]
background = "#1d1f21"
foreground = "#c5c8c6"

[colors.normal]
black   = "#1d1f21"
red     = "#cc6666"

[[keyboard.bindings]]
key = "N"
mods = "Control|Shift"
action = "CreateNewWindow"

[[keyboard.bindings]]
key = "V"
mods = "Control|Shift"
action = "Paste"

[hints]
alphabet = "jfkdls;ahgurieowpq"
[[hints.enabled]]
regex = "(ipfs:|ipns:|magnet:|mailto:|gemini://|gopher://|https://|http://|news:|file:|git://|ssh:|ftp://)[^\u0000-\u001f\u007f-\u009f<>\"\\s{-}\\^⟨⟩`]+"
hyperlinks = true
"##;

#[test]
fn example_toml_matches_toml_crate() {
    check_valid(EXAMPLE);
}

#[test]
fn example_toml_roundtrips_byte_for_byte() {
    assert_eq!(doc(EXAMPLE).to_string(), EXAMPLE);
}

#[test]
fn example_toml_edit_changes_one_line() {
    let mut d = doc(EXAMPLE);
    d.set("appearance.renderer", "gpu").unwrap();
    let new = d.to_string();
    let a: Vec<&str> = EXAMPLE.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    assert_eq!(a.len(), b.len());
    let diff = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    assert_eq!(diff, 1);
    assert!(new.contains("renderer        = \"gpu\"") || new.contains("renderer = \"gpu\""), "{new}");
}

#[test]
fn spec_example() {
    check_valid(SPEC_EXAMPLE);
}

#[test]
fn array_of_tables_corpus() {
    check_valid(PRODUCTS);
}

#[test]
fn string_corpus() {
    check_valid(STRINGS);
}

#[test]
fn number_corpus() {
    check_valid(NUMBERS);
}

#[test]
fn date_corpus() {
    check_valid(DATES);
}

#[test]
fn key_corpus() {
    check_valid(KEYS);
}

#[test]
fn terminal_config_corpus() {
    check_valid(TERMINAL_CONFIG);
}

#[test]
fn every_prefix_of_example_never_panics() {
    // Robustness: no truncation may panic the parser.
    let mut ok = 0;
    for (i, _) in EXAMPLE.char_indices() {
        if termira_toml::parse(&EXAMPLE[..i]).is_ok() {
            ok += 1;
        }
    }
    assert!(ok > 0);
}

#[test]
fn every_prefix_agrees_with_toml_on_acceptance() {
    // The `toml` crate follows TOML 1.1: we only compare "we accept
    // => they do too", never the reverse (commas/newlines in 1.1).
    for (i, _) in EXAMPLE.char_indices() {
        let p = &EXAMPLE[..i];
        if let Ok(mine) = termira_toml::parse(p) {
            let theirs: toml::Table = p.parse().unwrap_or_else(|e| panic!("toml rejects prefix {i}: {e}"));
            assert!(common::same(&mine, &toml::Value::Table(theirs)));
        }
    }
}
