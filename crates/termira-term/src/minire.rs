//! A small backtracking regular-expression engine (no dependencies).
//!
//! Supported: literals, `.`, classes `[a-z0-9_]` / `[^...]`, escapes `\d \w \s \D \W \S \b \B`,
//! anchors `^ $`, groups `( )` / `(?: )`, alternation `|`, quantifiers `* + ? {n} {n,} {n,m}`
//! with lazy variants (`*?`), and the `(?i)` prefix for case-insensitive matching.
//! Matching works on `char` slices, so match offsets are character indices.

#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Class(Vec<ClassItem>, bool),
    Start,
    End,
    WordB(bool),
    Group(Box<Node>),
    Alt(Vec<Node>),
    Seq(Vec<Node>),
    Repeat { node: Box<Node>, min: usize, max: usize, lazy: bool },
}

#[derive(Debug, Clone)]
enum ClassItem {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Debug, Clone)]
pub struct Regex {
    root: Node,
    icase: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid pattern: {}", self.0)
    }
}
impl std::error::Error for Error {}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn alt(&mut self) -> Result<Node, Error> {
        let mut branches = vec![self.seq()?];
        while self.peek() == Some('|') {
            self.i += 1;
            branches.push(self.seq()?);
        }
        Ok(if branches.len() == 1 { branches.pop().unwrap() } else { Node::Alt(branches) })
    }
    fn seq(&mut self) -> Result<Node, Error> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.quant(atom)?);
        }
        Ok(Node::Seq(items))
    }
    fn quant(&mut self, atom: Node) -> Result<Node, Error> {
        let (min, max) = match self.peek() {
            Some('*') => (0, usize::MAX),
            Some('+') => (1, usize::MAX),
            Some('?') => (0, 1),
            Some('{') => {
                // {n}, {n,}, {n,m}; anything else is a literal `{`.
                let save = self.i;
                let mut j = self.i + 1;
                let read_num = |j: &mut usize| -> Option<usize> {
                    let st = *j;
                    while self.s.get(*j).is_some_and(|c| c.is_ascii_digit()) {
                        *j += 1;
                    }
                    self.s[st..*j].iter().collect::<String>().parse().ok()
                };
                let lo = read_num(&mut j);
                let (min, max, ok) = match (lo, self.s.get(j)) {
                    (Some(n), Some('}')) => (n, n, true),
                    (Some(n), Some(',')) => {
                        j += 1;
                        let hi = read_num(&mut j);
                        (n, hi.unwrap_or(usize::MAX), self.s.get(j) == Some(&'}'))
                    }
                    _ => (0, 0, false),
                };
                if !ok {
                    self.i = save;
                    return Ok(atom);
                }
                if max < min {
                    return Err(Error("bad repetition range".into()));
                }
                self.i = j; // points at `}`; consumed by the shared `self.i += 1` below
                (min, max)
            }
            _ => return Ok(atom),
        };
        self.i += 1;
        let lazy = if self.peek() == Some('?') {
            self.i += 1;
            true
        } else {
            false
        };
        if matches!(atom, Node::Start | Node::End) {
            return Err(Error("cannot repeat an anchor".into()));
        }
        Ok(Node::Repeat { node: Box::new(atom), min, max, lazy })
    }
    fn atom(&mut self) -> Result<Node, Error> {
        let c = self.peek().ok_or_else(|| Error("unexpected end".into()))?;
        self.i += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                if self.s[self.i..].starts_with(&['?', ':']) {
                    self.i += 2;
                }
                let inner = self.alt()?;
                if self.peek() != Some(')') {
                    return Err(Error("unclosed group".into()));
                }
                self.i += 1;
                Node::Group(Box::new(inner))
            }
            '[' => self.class()?,
            '\\' => {
                let e = self.peek().ok_or_else(|| Error("trailing backslash".into()))?;
                self.i += 1;
                match e {
                    'd' => Node::Class(vec![ClassItem::Digit(true)], false),
                    'D' => Node::Class(vec![ClassItem::Digit(false)], false),
                    'w' => Node::Class(vec![ClassItem::Word(true)], false),
                    'W' => Node::Class(vec![ClassItem::Word(false)], false),
                    's' => Node::Class(vec![ClassItem::Space(true)], false),
                    'S' => Node::Class(vec![ClassItem::Space(false)], false),
                    'b' => Node::WordB(true),
                    'B' => Node::WordB(false),
                    'n' => Node::Char('\n'),
                    't' => Node::Char('\t'),
                    o => Node::Char(o),
                }
            }
            '*' | '+' | '?' => return Err(Error(format!("nothing to repeat before `{c}`"))),
            c => Node::Char(c),
        })
    }
    fn class(&mut self) -> Result<Node, Error> {
        let neg = if self.peek() == Some('^') {
            self.i += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek().ok_or_else(|| Error("unclosed class".into()))?;
            self.i += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = if c == '\\' {
                let e = self.peek().ok_or_else(|| Error("trailing backslash".into()))?;
                self.i += 1;
                match e {
                    'd' => {
                        items.push(ClassItem::Digit(true));
                        continue;
                    }
                    'w' => {
                        items.push(ClassItem::Word(true));
                        continue;
                    }
                    's' => {
                        items.push(ClassItem::Space(true));
                        continue;
                    }
                    'n' => '\n',
                    't' => '\t',
                    o => o,
                }
            } else {
                c
            };
            if self.peek() == Some('-') && self.s.get(self.i + 1).is_some_and(|n| *n != ']') {
                self.i += 1;
                let mut hi = self.peek().unwrap();
                self.i += 1;
                if hi == '\\' {
                    hi = self.peek().ok_or_else(|| Error("trailing backslash".into()))?;
                    self.i += 1;
                }
                if hi < lo {
                    return Err(Error("reversed range".into()));
                }
                items.push(ClassItem::Range(lo, hi));
            } else {
                items.push(ClassItem::Range(lo, lo));
            }
        }
        Ok(Node::Class(items, neg))
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl ClassItem {
    fn matches(&self, c: char, icase: bool) -> bool {
        match self {
            ClassItem::Range(lo, hi) => {
                if (*lo..=*hi).contains(&c) {
                    return true;
                }
                if icase {
                    let (l, u) = (c.to_ascii_lowercase(), c.to_ascii_uppercase());
                    (*lo..=*hi).contains(&l) || (*lo..=*hi).contains(&u)
                } else {
                    false
                }
            }
            ClassItem::Digit(p) => c.is_ascii_digit() == *p,
            ClassItem::Word(p) => is_word(c) == *p,
            ClassItem::Space(p) => c.is_whitespace() == *p,
        }
    }
}

struct Matcher<'a> {
    text: &'a [char],
    icase: bool,
    steps: usize,
}

const STEP_LIMIT: usize = 200_000;

impl Matcher<'_> {
    /// Match `node` at `i`, then call `k` with the end position; backtracks on `k` failure.
    fn m(&mut self, node: &Node, i: usize, k: &mut dyn FnMut(&mut Self, usize) -> bool) -> bool {
        self.steps += 1;
        if self.steps > STEP_LIMIT {
            return false;
        }
        match node {
            Node::Char(c) => match self.text.get(i) {
                Some(t) if t == c || (self.icase && t.to_lowercase().eq(c.to_lowercase())) => k(self, i + 1),
                _ => false,
            },
            Node::Any => match self.text.get(i) {
                Some(c) if *c != '\n' => k(self, i + 1),
                _ => false,
            },
            Node::Class(items, neg) => match self.text.get(i) {
                Some(c) => {
                    let hit = items.iter().any(|it| it.matches(*c, self.icase));
                    if hit != *neg {
                        k(self, i + 1)
                    } else {
                        false
                    }
                }
                None => false,
            },
            Node::Start => i == 0 && k(self, i),
            Node::End => i == self.text.len() && k(self, i),
            Node::WordB(want) => {
                let before = i > 0 && is_word(self.text[i - 1]);
                let after = i < self.text.len() && is_word(self.text[i]);
                ((before != after) == *want) && k(self, i)
            }
            Node::Group(n) => self.m(n, i, k),
            Node::Alt(bs) => {
                for b in bs {
                    if self.m(b, i, k) {
                        return true;
                    }
                }
                false
            }
            Node::Seq(items) => self.seq(items, i, k),
            Node::Repeat { node, min, max, lazy } => self.rep(node, *min, *max, *lazy, 0, i, k),
        }
    }

    fn seq(&mut self, items: &[Node], i: usize, k: &mut dyn FnMut(&mut Self, usize) -> bool) -> bool {
        match items.split_first() {
            None => k(self, i),
            Some((first, rest)) => self.m(first, i, &mut |me: &mut Self, j| me.seq(rest, j, k)),
        }
    }

    #[allow(clippy::too_many_arguments, clippy::if_same_then_else)]
    fn rep(&mut self, node: &Node, min: usize, max: usize, lazy: bool, count: usize, i: usize, k: &mut dyn FnMut(&mut Self, usize) -> bool) -> bool {
        let try_more = |me: &mut Self, k: &mut dyn FnMut(&mut Self, usize) -> bool| -> bool {
            if count >= max {
                return false;
            }
            me.m(node, i, &mut |me2: &mut Self, j| {
                if j == i && count >= min {
                    return false; // no progress
                }
                me2.rep(node, min, max, lazy, count + 1, j, k)
            })
        };
        #[allow(clippy::if_same_then_else)]
        if count < min {
            return try_more(self, k);
        }
        if lazy {
            k(self, i) || try_more(self, k)
        } else {
            try_more(self, k) || k(self, i)
        }
    }
}

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, Error> {
        let (icase, pat) = match pattern.strip_prefix("(?i)") {
            Some(p) => (true, p),
            None => (false, pattern),
        };
        let chars: Vec<char> = pat.chars().collect();
        let mut p = Parser { s: &chars, i: 0 };
        let root = p.alt()?;
        if p.i != chars.len() {
            return Err(Error("unmatched `)`".into()));
        }
        Ok(Regex { root, icase })
    }

    /// Escape a literal string so it can be used as a pattern.
    pub fn escape(s: &str) -> String {
        let mut o = String::new();
        for c in s.chars() {
            if "\\.+*?()|[]{}^$".contains(c) {
                o.push('\\');
            }
            o.push(c);
        }
        o
    }

    /// Match anchored at `start`; returns the end index (longest by backtracking order).
    pub fn match_at(&self, text: &[char], start: usize) -> Option<usize> {
        let mut mt = Matcher { text, icase: self.icase, steps: 0 };
        let mut end = None;
        mt.m(&self.root, start, &mut |_, j| {
            end = Some(j);
            true
        });
        end
    }

    /// First match at or after `from`: `(start, end)` in character indices.
    pub fn find_from(&self, text: &[char], from: usize) -> Option<(usize, usize)> {
        for s in from..=text.len() {
            if let Some(e) = self.match_at(text, s) {
                return Some((s, e));
            }
        }
        None
    }

    pub fn find_all(&self, text: &[char]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut at = 0;
        while at <= text.len() {
            match self.find_from(text, at) {
                Some((s, e)) => {
                    out.push((s, e));
                    at = if e > s { e } else { e + 1 };
                }
                None => break,
            }
        }
        out
    }

    pub fn is_match(&self, s: &str) -> bool {
        let t: Vec<char> = s.chars().collect();
        self.find_from(&t, 0).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(p: &str, s: &str) -> Option<String> {
        let t: Vec<char> = s.chars().collect();
        Regex::new(p).unwrap().find_from(&t, 0).map(|(a, b)| t[a..b].iter().collect())
    }

    #[test]
    fn basics() {
        assert_eq!(find("abc", "xxabcxx").as_deref(), Some("abc"));
        assert_eq!(find("a.c", "a-c").as_deref(), Some("a-c"));
        assert_eq!(find("^abc$", "abcd"), None);
        assert_eq!(find("[a-c]+", "xxabcabcdd").as_deref(), Some("abcabc"));
        assert_eq!(find("[^a-c]+", "abcxyzabc").as_deref(), Some("xyz"));
        assert_eq!(find(r"\d+", "ab 1234 cd").as_deref(), Some("1234"));
        assert_eq!(find("cat|dog", "hotdog").as_deref(), Some("dog"));
        assert_eq!(find("(ab)+c", "xababc").as_deref(), Some("ababc"));
    }

    #[test]
    fn quantifiers() {
        assert_eq!(find("a*", "").as_deref(), Some(""));
        assert_eq!(find("a+?", "aaa").as_deref(), Some("a"));
        assert_eq!(find("a{2}", "aaaa").as_deref(), Some("aa"));
        assert_eq!(find("a{2,}", "aaaa").as_deref(), Some("aaaa"));
        assert_eq!(find("a{1,3}", "aaaaa").as_deref(), Some("aaa"));
        assert_eq!(find("colou?r", "color").as_deref(), Some("color"));
        assert_eq!(find("x{", "x{").as_deref(), Some("x{"));
    }

    #[test]
    fn word_boundaries_and_case() {
        assert_eq!(find(r"\bfoo\b", "a foo b").as_deref(), Some("foo"));
        assert_eq!(find(r"\bfoo\b", "afoob"), None);
        assert_eq!(find("(?i)hello", "Say HeLLo").as_deref(), Some("HeLLo"));
        assert_eq!(find("(?i)[a-z]+", "ABC").as_deref(), Some("ABC"));
    }

    #[test]
    fn errors_and_escape() {
        assert!(Regex::new("(abc").is_err());
        assert!(Regex::new("*a").is_err());
        assert!(Regex::new("[abc").is_err());
        assert!(Regex::new("abc)").is_err());
        let e = Regex::escape("a.b*c");
        assert!(Regex::new(&e).unwrap().is_match("a.b*c"));
        assert!(!Regex::new(&e).unwrap().is_match("aXbbc"));
    }

    #[test]
    fn find_all_and_no_hang() {
        let t: Vec<char> = "a1 b22 c333".chars().collect();
        assert_eq!(Regex::new(r"\d+").unwrap().find_all(&t).len(), 3);
        // Catastrophic pattern is bounded by the step limit instead of hanging.
        let long: String = "a".repeat(40) + "b";
        let _ = Regex::new("(a+)+$").unwrap().is_match(&long);
    }
}
