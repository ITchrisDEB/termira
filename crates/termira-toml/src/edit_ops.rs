//! Edit operations on [`Document`]: `set`, `remove`, table creation.

use crate::edit::{Document, EditError, Splice};
use crate::parser::StmtKind;
use crate::ser;
use crate::value::{Origin, Table, Value};

fn err<T>(msg: impl Into<String>) -> Result<T, EditError> {
    Err(EditError(msg.into()))
}

fn segments(path: &str) -> Result<Vec<String>, EditError> {
    let segs = crate::path::parse(path).map_err(EditError)?;
    if segs.is_empty() {
        return err("empty path");
    }
    Ok(segs)
}

/// Renders a value, keeping the (literal) string style of the old one.
fn render_like(old: &str, v: &Value) -> String {
    if let Value::String(s) = v {
        if old.starts_with('\'') && !old.starts_with("'''") && !s.chars().any(|c| c == '\'' || c.is_control()) {
            return format!("'{s}'");
        }
    }
    ser::inline(v)
}

/// Writes `v` at `rest` inside an inline table value (creates the tables).
fn set_in(target: &mut Value, rest: &[String], v: Value) -> Result<(), EditError> {
    let Value::Table(t) = target else {
        return err("the path crosses a value that is not a table");
    };
    match rest {
        [k] => {
            t.insert(k.clone(), v);
            Ok(())
        }
        [k, tail @ ..] => {
            if !t.contains_key(k) {
                t.insert(k.clone(), Value::Table(Table::new()));
            }
            match t.get_mut(k) {
                Some(child) => set_in(child, tail, v),
                None => err("invalid path"),
            }
        }
        [] => err("empty path"),
    }
}

fn remove_in(target: &mut Value, rest: &[String]) -> bool {
    let Value::Table(t) = target else { return false };
    match rest {
        [k] => t.remove(k).is_some(),
        [k, tail @ ..] => t.get_mut(k).is_some_and(|c| remove_in(c, tail)),
        [] => false,
    }
}

fn is_aot(v: &Value) -> bool {
    matches!(v, Value::Array(a) if !a.is_empty() && a.iter().all(|e| matches!(e, Value::Table(_))))
}

impl Document {
    /// Sets the value at the dotted path: replaces the existing value without
    /// touching the rest (including the end-of-line comment), or inserts the
    /// key at the end of its table (creating `[table]` if needed).
    pub fn set(&mut self, path: &str, value: impl Into<Value>) -> Result<(), EditError> {
        self.set_inner(path, value.into(), None)
    }

    /// Like [`set`](Self::set); if the key is created, `comment` is written
    /// just above (one `# ...` line per comment line).
    pub fn set_with_comment(&mut self, path: &str, value: impl Into<Value>, comment: &str) -> Result<(), EditError> {
        self.set_inner(path, value.into(), Some(comment))
    }

    fn set_inner(&mut self, path: &str, value: Value, comment: Option<&str>) -> Result<(), EditError> {
        let segs = segments(path)?;
        let exists = self.root.get_segments(&segs).is_some();
        if exists {
            if let Some(i) = self.stmts.iter().rposition(|s| s.kind == StmtKind::KeyVal && s.full == segs) {
                let s = &self.stmts[i];
                let old = &self.src[s.val_start..s.val_end];
                let text = render_like(old, &value);
                // A comment aligned at the end of the line (more than one space before it) keeps its column, with at least one
                // space; a comment written right after the value stays right after it.
                let rest = &self.src[s.val_end..];
                let gap = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                if gap > 1 && rest[gap..].starts_with('#') && !old.contains('\n') && !text.contains('\n') && !rest[..gap].contains('\t') {
                    let want = (gap + old.chars().count()).saturating_sub(text.chars().count()).max(1);
                    return self.splice(vec![(s.val_start, s.val_end + gap, format!("{text}{}", " ".repeat(want)))]);
                }
                return self.splice(vec![(s.val_start, s.val_end, text)]);
            }
        }
        if let Some(i) = self
            .stmts
            .iter()
            .rposition(|s| s.kind == StmtKind::KeyVal && s.full.len() < segs.len() && segs.starts_with(&s.full))
        {
            let s = self.stmts[i].clone();
            let Some(mut sub) = self.root.get_segments(&s.full).cloned() else {
                return err("parent value not found");
            };
            set_in(&mut sub, &segs[s.full.len()..], value)?;
            return self.splice(vec![(s.val_start, s.val_end, ser::inline(&sub))]);
        }
        if exists {
            return err(format!("`{path}` is a table: remove it first (`remove`)"));
        }
        if matches!(value, Value::Table(_)) || is_aot(&value) {
            let text = ser::section(&segs, &value);
            return self.append_block(&text);
        }
        self.insert_entry(&segs, &value, comment)
    }

    fn comment_lines(&self, comment: Option<&str>, indent: &str) -> String {
        let nl = self.nl();
        comment
            .map(|c| c.lines().map(|l| if l.is_empty() { format!("{indent}#{nl}") } else { format!("{indent}# {l}{nl}") }).collect())
            .unwrap_or_default()
    }

    fn insert_entry(&mut self, segs: &[String], value: &Value, comment: Option<&str>) -> Result<(), EditError> {
        let nl = self.nl();
        let Some((key, parent)) = segs.split_last() else {
            return err("empty path");
        };
        let table = self.table_at(parent);
        let new_header = match table {
            None => true,
            Some(t) => !parent.is_empty() && t.origin == Origin::Implicit,
        };
        if new_header {
            let mut text = format!("[{}]{nl}", ser::join_path(parent));
            text.push_str(&self.comment_lines(comment, ""));
            text.push_str(&format!("{} = {}{nl}", ser::key(key), ser::inline(value)));
            return self.append_block(&text);
        }
        if table.is_some_and(|t| t.origin == Origin::Inline) {
            return err("the parent table is inline and cannot be extended this way");
        }
        // landing section: last header whose path is a prefix of the parent
        let mut cands: Vec<usize> = (0..self.stmts.len())
            .filter(|&i| {
                let s = &self.stmts[i];
                s.kind != StmtKind::KeyVal && s.path.len() <= parent.len() && parent.starts_with(&s.path)
            })
            .collect();
        cands.sort_by_key(|&i| (self.stmts[i].path.len(), i));
        let mut host = None;
        while let Some(i) = cands.pop() {
            let p = &self.stmts[i].path;
            let stale = self.stmts[i + 1..]
                .iter()
                .any(|s| s.kind == StmtKind::ArrayHeader && s.path.len() < p.len() && p.starts_with(&s.path));
            if !stale {
                host = Some(i);
                break;
            }
        }
        let depth = host.map_or(0, |i| self.stmts[i].path.len());
        let mut rel: Vec<String> = parent[depth..].to_vec();
        rel.push(key.clone());
        let last_kv = (host.map_or(0, |i| i + 1)..self.stmts.len())
            .take_while(|&i| self.stmts[i].kind == StmtKind::KeyVal)
            .last();
        let (pos, indent, trailer) = match (last_kv, host) {
            (Some(i), _) => {
                let s = &self.stmts[i];
                let ind: String = self.src[s.start..s.key_start].to_string();
                (s.end, ind, String::new())
            }
            (None, Some(h)) => (self.stmts[h].end, String::new(), String::new()),
            (None, None) => match self.stmts.first() {
                Some(_) => (self.attached_start(0), String::new(), nl.to_string()),
                None => (self.src.len(), String::new(), String::new()),
            },
        };
        let mut text = String::new();
        if pos > 0 && !self.src[..pos].ends_with('\n') {
            text.push_str(nl);
        }
        text.push_str(&self.comment_lines(comment, &indent));
        text.push_str(&format!("{indent}{} = {}{nl}", ser::join_path(&rel), ser::inline(value)));
        text.push_str(&trailer);
        self.splice(vec![(pos, pos, text)])
    }

    /// Appends a block of text at the end, separated by a blank line.
    fn append_block(&mut self, block: &str) -> Result<(), EditError> {
        let nl = self.nl();
        let mut text = String::new();
        if !self.src.is_empty() {
            if !self.src.ends_with('\n') {
                text.push_str(nl);
            }
            let blank = self.src.ends_with("\n\n") || self.src.ends_with("\r\n\r\n");
            if !blank {
                text.push_str(nl);
            }
        }
        text.push_str(&block.replace("\r\n", "\n").replace('\n', nl));
        let n = self.src.len();
        self.splice(vec![(n, n, text)])
    }

    /// Creates `[path]` if it does not exist yet (no effect otherwise).
    pub fn ensure_table(&mut self, path: &str) -> Result<(), EditError> {
        let segs = segments(path)?;
        match self.root.get_segments(&segs) {
            Some(Value::Table(_)) => Ok(()),
            Some(_) => err(format!("`{path}` already exists and is not a table")),
            None => {
                let nl = self.nl();
                self.append_block(&format!("[{}]{nl}", ser::join_path(&segs)))
            }
        }
    }

    /// Appends a new `[[path]]` element at the end of the document.
    pub fn push_table(&mut self, path: &str) -> Result<(), EditError> {
        let segs = segments(path)?;
        let nl = self.nl();
        self.append_block(&format!("[[{}]]{nl}", ser::join_path(&segs)))
    }

    /// Removes the key (with the comments stuck above it) or the table
    /// (header, contents, and subtables) and returns the old value.
    /// Removing an array of tables removes all of its elements.
    pub fn remove(&mut self, path: &str) -> Result<Option<Value>, EditError> {
        let segs = segments(path)?;
        let Some(old) = self.root.get_segments(&segs).cloned() else {
            return Ok(None);
        };
        let mut edits: Vec<Splice> = Vec::new();
        if let Some(i) = self.stmts.iter().rposition(|s| s.kind == StmtKind::KeyVal && s.full == segs) {
            edits.push((self.attached_start(i), self.stmts[i].end, String::new()));
        } else if let Some(i) = self
            .stmts
            .iter()
            .rposition(|s| s.kind == StmtKind::KeyVal && s.full.len() < segs.len() && segs.starts_with(&s.full))
        {
            let s = self.stmts[i].clone();
            let Some(mut sub) = self.root.get_segments(&s.full).cloned() else {
                return err("parent value not found");
            };
            if !remove_in(&mut sub, &segs[s.full.len()..]) {
                return Ok(None);
            }
            edits.push((s.val_start, s.val_end, ser::inline(&sub)));
        } else {
            for (i, s) in self.stmts.iter().enumerate() {
                let hit = match s.kind {
                    StmtKind::KeyVal => s.full.starts_with(&segs),
                    _ => s.path.starts_with(&segs),
                };
                if hit {
                    edits.push((self.attached_start(i), s.end, String::new()));
                }
            }
        }
        self.splice(edits)?;
        Ok(Some(old))
    }
}
