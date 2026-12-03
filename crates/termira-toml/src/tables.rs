//! TOML semantic rules: header declaration, dotted keys,
//! detection of redefinitions.

use crate::value::{Origin, Table, Value};

/// Key with its offset in the source.
pub(crate) type Key = (String, usize);
/// Semantic error: (offset, message).
pub(crate) type SemErr = (usize, String);

fn not_table(k: &str) -> String {
    format!("key `{k}` already exists and is not a table")
}

/// Current table designated by an already validated header path.
pub(crate) fn current_mut<'a>(root: &'a mut Table, path: &[String]) -> Option<&'a mut Table> {
    let mut t = root;
    for k in path {
        t = match t.get_mut(k)? {
            Value::Table(c) => c,
            Value::Array(a) => match a.last_mut() {
                Some(Value::Table(c)) => c,
                _ => return None,
            },
            _ => return None,
        };
    }
    Some(t)
}

/// Declares `[a.b]` (or `[[a.b]]` if `is_array`).
pub(crate) fn declare_header(root: &mut Table, keys: &[Key], is_array: bool) -> Result<(), SemErr> {
    let Some(((last, loff), parents)) = keys.split_last() else {
        return Err((0, "empty header".into()));
    };
    let mut t = root;
    for (k, off) in parents {
        if !t.contains_key(k) {
            t.insert(k.clone(), Value::Table(Table::with_origin(Origin::Implicit)));
        }
        t = match t.get_mut(k) {
            Some(Value::Table(c)) if c.origin == Origin::Inline => {
                return Err((*off, format!("inline table `{k}` is frozen and cannot be extended")));
            }
            Some(Value::Table(c)) => c,
            Some(Value::Array(a)) => match a.last_mut() {
                Some(Value::Table(c)) if c.origin != Origin::Inline => c,
                _ => return Err((*off, format!("`{k}` is a static array, not an array of tables"))),
            },
            _ => return Err((*off, not_table(k))),
        };
    }
    let fresh = Table::with_origin(Origin::Explicit);
    match (t.get_mut(last), is_array) {
        (None, false) => {
            t.insert(last.clone(), Value::Table(fresh));
        }
        (None, true) => {
            t.insert(last.clone(), Value::Array(vec![Value::Table(fresh)]));
        }
        (Some(Value::Table(c)), false) if c.origin == Origin::Implicit => c.origin = Origin::Explicit,
        (Some(Value::Table(c)), false) => {
            let why = match c.origin {
                Origin::Dotted => "it was already defined by dotted keys",
                Origin::Inline => "it is an inline table",
                _ => "it is already defined",
            };
            return Err((*loff, format!("table `{last}` cannot be redefined: {why}")));
        }
        (Some(Value::Array(a)), true)
            if matches!(a.first(), Some(Value::Table(f)) if f.origin != Origin::Inline) =>
        {
            a.push(Value::Table(fresh));
        }
        (Some(Value::Array(_)), true) => {
            return Err((*loff, format!("`{last}` is a static array: `[[{last}]]` is impossible")));
        }
        (Some(_), true) => return Err((*loff, format!("`{last}` already exists and is not an array of tables"))),
        (Some(_), false) => return Err((*loff, format!("key `{last}` is already defined"))),
    }
    Ok(())
}

/// Inserts `a.b.c = value` into `t`.
pub(crate) fn insert_dotted(t: &mut Table, keys: &[Key], value: Value) -> Result<(), SemErr> {
    let Some(((last, loff), parents)) = keys.split_last() else {
        return Err((0, "empty key".into()));
    };
    let mut t = t;
    for (k, off) in parents {
        if !t.contains_key(k) {
            t.insert(k.clone(), Value::Table(Table::with_origin(Origin::Dotted)));
        }
        t = match t.get_mut(k) {
            Some(Value::Table(c)) if c.origin == Origin::Dotted => c,
            Some(Value::Table(_)) => {
                return Err((*off, format!(
                    "table `{k}` is defined by a header or inline: dotted keys are not allowed"
                )));
            }
            _ => return Err((*off, not_table(k))),
        };
    }
    if t.contains_key(last) {
        return Err((*loff, format!("key `{last}` is already defined")));
    }
    t.insert(last.clone(), value);
    Ok(())
}
