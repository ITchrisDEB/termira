# termira-toml: TOML 1.0 with no dependency

Crate `crates/termira-toml` (MIT, std only; the `toml` crate is used
only as a dev-dependency to compare value trees in the tests).

## Modules

| Module | Role |
|---|---|
| `parser`, `strings`, `numbers`, `tables`, `datetime` | complete TOML 1.0 parser |
| `error` | `Error`: line, column, excerpt, expected, suggestion |
| `value` | `Value` and `Table` (insertion order kept) |
| `edit`, `edit_ops` | editable `Document` that preserves formatting |
| `ser` | readable serializer |
| `decode`, `decode_impls`, `macros` | `FromToml` / `ToToml`, `toml_struct!`, `toml_enum!` |

## Parsing

```rust
let v = termira_toml::parse(src)?;          // Value::Table
v.get_path("appearance.renderer");     // dotted path
```

All of TOML 1.0 is accepted: tables, arrays of tables, inline tables, four
string forms, integers (decimal, hex, octal, binary, `_`), floats
(`inf`, `nan`), booleans, dates/times (with offset, local). Redefinition
rules are applied (duplicate key, redefined table, frozen inline table,
non-extensible static array, dotted keys vs headers). An initial BOM
is tolerated. Nesting is limited to 128 levels.

Errors are displayed like this:

```
TOML error (line 2, column 8): unrecognized value `hello`
   |
 2 | name = hello
   |        ^
   = expected: quoted string, number, `true`/`false`, date, array or table
   = suggestion: write "hello"
```

## Editable document

`Document` keeps the source text; each edit is a targeted replacement
followed by a fresh parse (the result is therefore always validated, and on
failure the document is unchanged). With no modification, `to_string()` gives back the
text byte for byte (CRLF, BOM, spacing, comments included).

```rust
let mut d = Document::parse(&text)?;
d.set("appearance.renderer", "gpu")?;                  // touches only the value
d.set_with_comment("appearance.tab_bar", "auto", "auto | always | never")?;
d.ensure_table("broadcast")?;  d.push_table("hints.rules")?;
let previous = d.remove("general.watch_config")?;
```

Rules: the replaced value keeps its end-of-line comment and the literal
string style; a new key is inserted after the last key of its
table, with the neighboring indentation and the document's line ending; a missing
table is created at the end of the file; `remove` also removes the comments
stuck above. Inline tables are editable (the inline table is
then re-emitted on one line).

## Serializer

`termira_toml::to_string(&value)`: simple values first, then `[sub.tables]` and
`[[arrays]]`, implicit parent tables with no header, multiline strings
for `\n`, arrays of more than 80 columns on several lines.

## Decoding without serde

```rust
struct Profile { name: String, size: f64, theme: Option<String> }
termira_toml::toml_struct!(Profile { name: String, size: f64 = 12.0, theme: Option<String> });
enum Mode { Auto, Dark }
termira_toml::toml_enum!(Mode { Auto = "auto", Dark = "dark" });

let cfg: Config = termira_toml::from_str(&text)?;   // LoadError::{Parse, Decode}
```

* `Option<T>` is optional, `= value` gives a default, the rest is required.
* Unknown keys rejected: `profiles.default.fontsize: unknown key` with
  "did you mean `font_size`?".
* The error path is complete (`profiles.default.font_size`,
  `keybindings[2].action`) and `Document::decode` adds line and column.
* Manual writing is possible: `TableReader` (`field`, `field_or`, `raw`,
  `finish`) and `TableBuilder`.

## Known limits

* Edit by path: an array of tables is addressed by its LAST
  element; no index. `remove` of an array of tables removes every element.
* Changing a key of an inline table re-emits that table on one line.
* A table (or an array of tables) cannot be replaced by `set`:
  remove it first.
* Multiline strings keep their `\r\n`. Fractional seconds
  are truncated to 9 digits.
* TOML 1.1 (newlines inside inline tables, trailing comma,
  times without seconds) is refused on purpose.
* Integers `u64` > `i64::MAX` encode as `i64::MAX`.
* TOML key names are those of the Rust fields (no renaming in `toml_struct!`).
