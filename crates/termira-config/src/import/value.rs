//! Value model shared by JSON and XML plists, with both parsers.
//!
//! Written by hand: termira-config is not allowed to gain a dependency. They are deliberately
//! strict about structure but lenient about what is unused (dates, binary data).

/// Dynamic value. Objects keep the file's order.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(Vec<(String, Val)>),
}

impl Val {
    pub fn get(&self, key: &str) -> Option<&Val> {
        match self {
            Val::Obj(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Val::Num(n) => Some(*n),
            Val::Str(s) => s.trim().parse().ok(),
            Val::Bool(b) => Some(*b as u8 as f64),
            _ => None,
        }
    }
    /// Lenient boolean: `true`, `"Yes"`, `1`...
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Val::Bool(b) => Some(*b),
            Val::Num(n) => Some(*n != 0.0),
            Val::Str(s) => match s.trim().to_lowercase().as_str() {
                "yes" | "true" | "1" | "on" => Some(true),
                "no" | "false" | "0" | "off" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Val]> {
        match self {
            Val::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_obj(&self) -> Option<&[(String, Val)]> {
        match self {
            Val::Obj(o) => Some(o),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

struct J<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

pub fn parse_json(text: &str) -> Result<Val, String> {
    let mut j = J { s: text.as_bytes(), i: 0, depth: 0 };
    j.ws();
    let v = j.value()?;
    j.ws();
    if j.i != j.s.len() {
        return Err(format!("trailing data at byte {}", j.i));
    }
    Ok(v)
}

impl J<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Result<(), String> {
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected `{}` at byte {}", c as char, self.i))
        }
    }
    fn lit(&mut self, w: &str, v: Val) -> Result<Val, String> {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            Err(format!("unexpected token at byte {}", self.i))
        }
    }
    fn value(&mut self) -> Result<Val, String> {
        if self.depth > 64 {
            return Err("nesting too deep".into());
        }
        match self.s.get(self.i) {
            None => Err("unexpected end of input".into()),
            Some(b'{') => {
                self.depth += 1;
                self.i += 1;
                let mut o = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                } else {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        self.ws();
                        self.eat(b':')?;
                        self.ws();
                        let v = self.value()?;
                        o.push((k, v));
                        self.ws();
                        match self.s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b'}') => {
                                self.i += 1;
                                break;
                            }
                            _ => return Err(format!("expected `,` or `}}` at byte {}", self.i)),
                        }
                    }
                }
                self.depth -= 1;
                Ok(Val::Obj(o))
            }
            Some(b'[') => {
                self.depth += 1;
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    loop {
                        self.ws();
                        a.push(self.value()?);
                        self.ws();
                        match self.s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            _ => return Err(format!("expected `,` or `]` at byte {}", self.i)),
                        }
                    }
                }
                self.depth -= 1;
                Ok(Val::Arr(a))
            }
            Some(b'"') => Ok(Val::Str(self.string()?)),
            Some(b't') => self.lit("true", Val::Bool(true)),
            Some(b'f') => self.lit("false", Val::Bool(false)),
            Some(b'n') => self.lit("null", Val::Null),
            Some(_) => {
                let st = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[st..self.i]).unwrap_or("");
                t.parse::<f64>().map(Val::Num).map_err(|_| format!("invalid number at byte {st}"))
            }
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else { return Err("unterminated string".into()) };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else { return Err("unterminated escape".into()) };
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'/' | b'\\' | b'"' => out.push(e),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) && self.s[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3ff);
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                            let mut b = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                        }
                        _ => return Err(format!("bad escape at byte {}", self.i)),
                    }
                }
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| "invalid UTF-8 in string".to_string())
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.i..self.i + 4).ok_or("short \\u escape")?;
        self.i += 4;
        u32::from_str_radix(std::str::from_utf8(h).unwrap_or("x"), 16).map_err(|_| "bad \\u escape".to_string())
    }
}

// ---------------------------------------------------------------------------
// plist XML
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum Tok {
    Open(String),
    Close(String),
    Empty(String),
    Text(String),
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        if let Some(q) = rest.find(';') {
            let ent = &rest[1..q];
            let rep = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
                e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = rep {
                out.push(c);
                rest = &rest[q + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let mut toks = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('<') {
            if let Some(r2) = r.strip_prefix("!--") {
                let e = r2.find("-->").ok_or("unterminated comment")?;
                rest = &r2[e + 3..];
            } else if let Some(r2) = r.strip_prefix("![CDATA[") {
                let e = r2.find("]]>").ok_or("unterminated CDATA")?;
                toks.push(Tok::Text(r2[..e].to_string()));
                rest = &r2[e + 3..];
            } else if r.starts_with('?') {
                let e = r.find("?>").ok_or("unterminated processing instruction")?;
                rest = &r[e + 2..];
            } else if r.starts_with('!') {
                // DOCTYPE: skip until `>` (an internal subset `[...]` is tolerated).
                let mut depth = 0i32;
                let mut end = None;
                for (i, c) in r.char_indices() {
                    match c {
                        '[' => depth += 1,
                        ']' => depth -= 1,
                        '>' if depth <= 0 => {
                            end = Some(i);
                            break;
                        }
                        _ => {}
                    }
                }
                rest = &r[end.ok_or("unterminated DOCTYPE")? + 1..];
            } else {
                let e = r.find('>').ok_or("unterminated tag")?;
                let inner = r[..e].trim();
                rest = &r[e + 1..];
                if let Some(n) = inner.strip_prefix('/') {
                    toks.push(Tok::Close(n.trim().to_string()));
                } else if let Some(n) = inner.strip_suffix('/') {
                    let name = n.split_whitespace().next().unwrap_or("");
                    toks.push(Tok::Empty(name.to_string()));
                } else {
                    let name = inner.split_whitespace().next().unwrap_or("");
                    toks.push(Tok::Open(name.to_string()));
                }
            }
        } else {
            let e = rest.find('<').unwrap_or(rest.len());
            let t = &rest[..e];
            if !t.trim().is_empty() {
                toks.push(Tok::Text(unescape(t)));
            }
            rest = &rest[e..];
        }
    }
    Ok(toks)
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

/// Parse an XML plist (`<plist><dict>...`) and return the root object.
pub fn parse_plist(text: &str) -> Result<Val, String> {
    let mut p = P { t: tokenize(text)?, i: 0 };
    match p.t.get(p.i) {
        Some(Tok::Open(n)) if n == "plist" => p.i += 1,
        _ => return Err("not a plist document (missing <plist>)".into()),
    }
    p.value(0)
}

impl P {
    fn text_until_close(&mut self, name: &str) -> Result<String, String> {
        let mut s = String::new();
        loop {
            match self.t.get(self.i) {
                Some(Tok::Text(t)) => {
                    s.push_str(t);
                    self.i += 1;
                }
                Some(Tok::Close(n)) if n == name => {
                    self.i += 1;
                    return Ok(s);
                }
                _ => return Err(format!("expected </{name}>")),
            }
        }
    }
    fn value(&mut self, depth: usize) -> Result<Val, String> {
        if depth > 64 {
            return Err("nesting too deep".into());
        }
        let tok = self.t.get(self.i).ok_or("unexpected end of plist")?;
        match tok {
            Tok::Empty(n) => {
                let v = match n.as_str() {
                    "true" => Val::Bool(true),
                    "false" => Val::Bool(false),
                    "dict" => Val::Obj(vec![]),
                    "array" => Val::Arr(vec![]),
                    "string" | "data" | "date" => Val::Str(String::new()),
                    other => return Err(format!("unexpected <{other}/>")),
                };
                self.i += 1;
                Ok(v)
            }
            Tok::Open(n) => {
                let n = n.clone();
                self.i += 1;
                match n.as_str() {
                    "dict" => {
                        let mut o = Vec::new();
                        loop {
                            match self.t.get(self.i) {
                                Some(Tok::Close(c)) if c == "dict" => {
                                    self.i += 1;
                                    break;
                                }
                                Some(Tok::Open(k)) if k == "key" => {
                                    self.i += 1;
                                    let key = self.text_until_close("key")?;
                                    let v = self.value(depth + 1)?;
                                    o.push((key, v));
                                }
                                _ => return Err("expected <key> in <dict>".into()),
                            }
                        }
                        Ok(Val::Obj(o))
                    }
                    "array" => {
                        let mut a = Vec::new();
                        loop {
                            if let Some(Tok::Close(c)) = self.t.get(self.i) {
                                if c == "array" {
                                    self.i += 1;
                                    break;
                                }
                            }
                            a.push(self.value(depth + 1)?);
                        }
                        Ok(Val::Arr(a))
                    }
                    "string" | "data" | "date" => Ok(Val::Str(self.text_until_close(&n)?.trim_matches('\n').to_string())),
                    "real" | "integer" => {
                        let t = self.text_until_close(&n)?;
                        t.trim().parse::<f64>().map(Val::Num).map_err(|_| format!("invalid number `{}`", t.trim()))
                    }
                    other => Err(format!("unexpected <{other}>")),
                }
            }
            _ => Err("unexpected token in plist".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_basic() {
        let v = parse_json(r#"{"a": [1, 2.5, "x\né"], "b": {"c": true, "d": null}}"#).unwrap();
        assert_eq!(v.get("a").unwrap().as_arr().unwrap().len(), 3);
        assert_eq!(v.get("a").unwrap().as_arr().unwrap()[2].as_str(), Some("x\né"));
        assert_eq!(v.get("b").unwrap().get("c").unwrap().as_bool(), Some(true));
        assert_eq!(v.get("b").unwrap().get("d"), Some(&Val::Null));
    }

    #[test]
    fn json_surrogates_and_numbers() {
        let v = parse_json(r#"["😀", -1.5e2, 0]"#).unwrap();
        let a = v.as_arr().unwrap();
        assert_eq!(a[0].as_str(), Some("😀"));
        assert_eq!(a[1].as_f64(), Some(-150.0));
    }

    #[test]
    fn json_errors() {
        assert!(parse_json("{").is_err());
        assert!(parse_json("[1,]").is_err());
        assert!(parse_json(r#"{"a" 1}"#).is_err());
        assert!(parse_json("[1] x").is_err());
        assert!(parse_json(r#""abc"#).is_err());
        assert!(parse_json(&"[".repeat(200)).is_err());
    }

    #[test]
    fn json_empty_containers() {
        assert_eq!(parse_json("{}").unwrap(), Val::Obj(vec![]));
        assert_eq!(parse_json(" [ ] ").unwrap(), Val::Arr(vec![]));
    }

    #[test]
    fn plist_basic() {
        let x = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><!-- c -->
<dict>
  <key>Name</key><string>A &amp; B</string>
  <key>N</key><integer>3</integer>
  <key>R</key><real>0.25</real>
  <key>T</key><true/>
  <key>L</key><array><string>x</string><false/></array>
  <key>E</key><dict/>
</dict></plist>"#;
        let v = parse_plist(x).unwrap();
        assert_eq!(v.get("Name").unwrap().as_str(), Some("A & B"));
        assert_eq!(v.get("N").unwrap().as_f64(), Some(3.0));
        assert_eq!(v.get("R").unwrap().as_f64(), Some(0.25));
        assert_eq!(v.get("T").unwrap().as_bool(), Some(true));
        assert_eq!(v.get("L").unwrap().as_arr().unwrap().len(), 2);
        assert_eq!(v.get("E"), Some(&Val::Obj(vec![])));
    }

    #[test]
    fn plist_errors() {
        assert!(parse_plist("<dict></dict>").is_err());
        assert!(parse_plist("<plist><dict><key>a</key></dict></plist>").is_err());
        assert!(parse_plist("<plist><dict><string>a</string></dict></plist>").is_err());
        assert!(parse_plist("<plist><real>abc</real></plist>").is_err());
    }

    #[test]
    fn entities() {
        assert_eq!(unescape("a&lt;b&#65;&#x42;&bogus;"), "a<bA" .to_string() + "B&bogus;");
    }
}
