//! Segmentation into extended grapheme clusters (UAX #29, rules GB1 through GB13 and GB9c).

use crate::tables::gcb::GCB;
use crate::tables::lookup;

/// `Grapheme_Cluster_Break` values (the low 4 bits of the table byte).
pub(crate) mod gcb {
    pub const CR: u8 = 1;
    pub const LF: u8 = 2;
    pub const CONTROL: u8 = 3;
    pub const EXTEND: u8 = 4;
    pub const ZWJ: u8 = 5;
    pub const RI: u8 = 6;
    pub const PREPEND: u8 = 7;
    pub const SPACING_MARK: u8 = 8;
    pub const L: u8 = 9;
    pub const V: u8 = 10;
    pub const T: u8 = 11;
    pub const LV: u8 = 12;
    pub const LVT: u8 = 13;
}

/// Segmentation properties of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Props {
    pub gcb: u8,
    pub ext_pict: bool,
    /// `Emoji_Modifier_Base`: accepts a skin-tone modifier (U+1F3FB..1F3FF).
    pub em_base: bool,
    /// 0: none; 1: Consonant; 2: Linker; 3: Extend (Indic_Conjunct_Break).
    pub incb: u8,
}

/// Properties of a character (fast path for ASCII).
#[inline]
/// Segmentation and emoji properties of a character.
pub fn props(c: char) -> Props {
    let b = if c.is_ascii() {
        match c {
            '\r' => gcb::CR,
            '\n' => gcb::LF,
            '\0'..='\x1f' | '\x7f' => gcb::CONTROL,
            _ => 0,
        }
    } else {
        lookup(GCB, c, 0)
    };
    Props {
        gcb: b & 0x0F,
        ext_pict: b & 0x10 != 0,
        em_base: b & 0x80 != 0,
        incb: (b >> 5) & 3,
    }
}

/// State of the break rule between two consecutive characters.
#[derive(Default, Clone, Copy)]
struct State {
    /// Number of consecutive regional indicators already seen.
    ri: u32,
    /// GB11: 0 nothing, 1 = ExtPict Extend*, 2 = ExtPict Extend* ZWJ.
    emoji: u8,
    /// GB9c: 2 = we just read `Linker (Extend|Linker)*`, 0 otherwise. The Unicode 18 rule
    /// (confirmed by GraphemeBreakTest.txt 18.0.0) no longer requires a consonant before the Linker;
    /// in Unicode 15.1 through 17 it was `Consonant (Extend|Linker)* Linker (Extend|Linker)* × Consonant`.
    incb: u8,
}

impl State {
    /// Updates the state after consuming a character.
    fn feed(&mut self, p: Props) {
        self.ri = if p.gcb == gcb::RI { self.ri + 1 } else { 0 };
        self.emoji = match (p.ext_pict, p.gcb, self.emoji) {
            (true, _, _) => 1,
            (_, gcb::EXTEND, 1) => 1,
            (_, gcb::ZWJ, 1) => 2,
            _ => 0,
        };
        self.incb = match (p.incb, self.incb) {
            (2, _) => 2,
            (3, s) => s,
            _ => 0,
        };
    }
}

/// True if there is a break between `a` (previous) and `b` (next), the state covering the text up to `a`.
fn is_break(a: Props, b: Props, st: &State) -> bool {
    use gcb::*;
    match (a.gcb, b.gcb) {
        (CR, LF) => false,                                       // GB3
        (CR | LF | CONTROL, _) | (_, CR | LF | CONTROL) => true, // GB4, GB5
        (L, L | V | LV | LVT) => false,                          // GB6
        (LV | V, V | T) => false,                                // GB7
        (LVT | T, T) => false,                                   // GB8
        (_, EXTEND | ZWJ) => false,                              // GB9
        (_, SPACING_MARK) => false,                              // GB9a
        (PREPEND, _) => false,                                   // GB9b
        _ if st.incb == 2 && b.incb == 1 => false,               // GB9c
        _ if st.emoji == 2 && b.ext_pict => false,               // GB11
        (RI, RI) => st.ri & 1 == 0,                              // GB12, GB13
        _ => true,                                               // GB999
    }
}

/// Byte length of the first cluster of `s` (0 if `s` is empty).
pub fn next_grapheme_len(s: &str) -> usize {
    let mut it = s.char_indices();
    let Some((_, first)) = it.next() else {
        return 0;
    };
    // Fast path: two ASCII characters with no CR.
    if first.is_ascii() && first != '\r' {
        match s.as_bytes().get(1) {
            None => return 1,
            Some(&n) if n < 0x80 => return 1,
            _ => {}
        }
    }
    let mut prev = props(first);
    let mut st = State::default();
    st.feed(prev);
    for (i, c) in it {
        let p = props(c);
        if is_break(prev, p, &st) {
            return i;
        }
        st.feed(p);
        prev = p;
    }
    s.len()
}

/// Iterator over the grapheme clusters of a string.
#[derive(Clone, Debug)]
pub struct Graphemes<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Graphemes<'a> {
    type Item = &'a str;
    fn next(&mut self) -> Option<&'a str> {
        let n = next_grapheme_len(self.rest);
        if n == 0 {
            return None;
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Some(head)
    }
}

/// Iterator `(byte offset, cluster)`.
#[derive(Clone, Debug)]
pub struct GraphemeIndices<'a> {
    base: usize,
    inner: Graphemes<'a>,
}

impl<'a> Iterator for GraphemeIndices<'a> {
    type Item = (usize, &'a str);
    fn next(&mut self) -> Option<(usize, &'a str)> {
        let g = self.inner.next()?;
        let at = self.base;
        self.base += g.len();
        Some((at, g))
    }
}

/// Splits `s` into extended grapheme clusters.
pub fn graphemes(s: &str) -> Graphemes<'_> {
    Graphemes { rest: s }
}

/// Like [`graphemes`], with the byte offset of each cluster.
pub fn grapheme_indices(s: &str) -> GraphemeIndices<'_> {
    GraphemeIndices {
        base: 0,
        inner: graphemes(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(s: &str) -> Vec<&str> {
        graphemes(s).collect()
    }

    #[test]
    fn ascii_et_crlf() {
        assert_eq!(g("abc"), ["a", "b", "c"]);
        assert_eq!(g("a\r\nb"), ["a", "\r\n", "b"]);
        assert_eq!(g("\n\r"), ["\n", "\r"]);
        assert_eq!(g(""), Vec::<&str>::new());
    }

    #[test]
    fn combinants_et_zwj() {
        assert_eq!(g("e\u{301}x"), ["e\u{301}", "x"]);
        let famille = "👨\u{200D}👩\u{200D}👧\u{200D}👦";
        assert_eq!(g(famille), [famille]);
        // ZWJ before a non-pictograph: break.
        assert_eq!(g("a\u{200D}b"), ["a\u{200D}", "b"]);
    }

    #[test]
    fn drapeaux() {
        assert_eq!(g("🇫🇷🇩🇪"), ["🇫🇷", "🇩🇪"]);
        assert_eq!(g("🇫🇷🇩"), ["🇫🇷", "🇩"]);
        assert_eq!(g("🇦🇧🇨"), ["🇦🇧", "🇨"]);
    }

    #[test]
    fn conjoint_indic_unicode_18() {
        assert_eq!(g("क्ष"), ["क्ष"]);
        assert_eq!(g("\u{094D}क"), ["\u{094D}क"]);
        assert_eq!(g("कष"), ["क", "ष"]);
    }

    #[test]
    fn indices() {
        let v: Vec<_> = grapheme_indices("a🇫🇷e\u{301}").collect();
        assert_eq!(v, [(0, "a"), (1, "🇫🇷"), (9, "e\u{301}")]);
    }
}
