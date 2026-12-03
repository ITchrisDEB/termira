//! Bidirectional classes, embedding levels, mirrors, and paired brackets (UAX #9).

use crate::tables::bidi_pairs::{BRACKETS, MIRRORS};
use crate::tables::{bidi_class::BIDI_CLASS, lookup};

/// `Bidi_Class` property (the order follows the generated table; `L` is 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
#[allow(clippy::upper_case_acronyms)]
pub enum BidiClass {
    L,
    R,
    AL,
    EN,
    ES,
    ET,
    AN,
    CS,
    NSM,
    BN,
    B,
    S,
    WS,
    ON,
    LRE,
    LRO,
    RLE,
    RLO,
    PDF,
    LRI,
    RLI,
    FSI,
    PDI,
}

const ALL: [BidiClass; 23] = {
    use BidiClass::*;
    [
        L, R, AL, EN, ES, ET, AN, CS, NSM, BN, B, S, WS, ON, LRE, LRO, RLE, RLO, PDF, LRI, RLI,
        FSI, PDI,
    ]
};

impl BidiClass {
    /// Isolate initiator: LRI, RLI, FSI.
    pub fn is_isolate_initiator(self) -> bool {
        matches!(self, BidiClass::LRI | BidiClass::RLI | BidiClass::FSI)
    }
    /// Removed by rule X9 (embedding codes and BN).
    pub fn is_removed_by_x9(self) -> bool {
        use BidiClass::*;
        matches!(self, LRE | RLE | LRO | RLO | PDF | BN)
    }
    /// “Neutral or isolate” (NI) of rules N1 and N2.
    pub fn is_neutral_or_isolate(self) -> bool {
        use BidiClass::*;
        matches!(self, B | S | WS | ON | FSI | LRI | RLI | PDI)
    }
}

/// Bidirectional class of a character.
#[inline]
pub fn bidi_class(c: char) -> BidiClass {
    if c.is_ascii() {
        return ascii_class(c as u8);
    }
    ALL[lookup(BIDI_CLASS, c, 0) as usize]
}

fn ascii_class(b: u8) -> BidiClass {
    use BidiClass::*;
    match b {
        b'\n' | b'\r' | 0x1C..=0x1E => B,
        b'\t' | 0x0B | 0x1F => S,
        0x0C | b' ' => WS,
        0..=8 | 0x0E..=0x1B | 0x7F => BN,
        b'0'..=b'9' => EN,
        b'+' | b'-' => ES,
        b'#' | b'$' | b'%' => ET,
        b',' | b'.' | b'/' | b':' => CS,
        b'A'..=b'Z' | b'a'..=b'z' => L,
        _ => ON,
    }
}

/// Bidi embedding level: even = left-to-right, odd = right-to-left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Level(pub u8);

impl Level {
    pub const LTR: Level = Level(0);
    pub const RTL: Level = Level(1);
    /// Maximum explicit embedding depth (BD2).
    pub const MAX_DEPTH: u8 = 125;
    pub fn is_rtl(self) -> bool {
        self.0 % 2 == 1
    }
    pub fn is_ltr(self) -> bool {
        !self.is_rtl()
    }
    pub fn number(self) -> u8 {
        self.0
    }
}

/// Mirror glyph (`Bidi_Mirroring_Glyph`) of a character, for example `(` -> `)`.
pub fn mirror(c: char) -> Option<char> {
    let cp = c as u32;
    MIRRORS
        .binary_search_by_key(&cp, |e| e.0)
        .ok()
        .and_then(|i| char::from_u32(MIRRORS[i].1))
}

/// Paired-bracket type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Open,
    Close,
}

/// Paired bracket: (pair identifier, type). The identifier is the code point of the opener,
/// normalized for the canonical equivalence U+2329/U+232A = U+3008/U+3009 (BD16).
pub fn bracket(c: char) -> Option<(u32, Bracket)> {
    let cp = c as u32;
    let i = BRACKETS.binary_search_by_key(&cp, |e| e.0).ok()?;
    let (_, other, kind) = BRACKETS[i];
    let canon = |x: u32| match x {
        0x2329 => 0x3008,
        x => x,
    };
    if kind == 0 {
        Some((canon(cp), Bracket::Open))
    } else {
        Some((canon(other), Bracket::Close))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_rapide_identique_aux_tables() {
        for b in 0u8..0x80 {
            let c = b as char;
            assert_eq!(
                ascii_class(b),
                ALL[lookup(BIDI_CLASS, c, 0) as usize],
                "U+{b:04X}"
            );
        }
    }

    #[test]
    fn classes_usuelles() {
        assert_eq!(bidi_class('a'), BidiClass::L);
        assert_eq!(bidi_class('א'), BidiClass::R);
        assert_eq!(bidi_class('ع'), BidiClass::AL);
        assert_eq!(bidi_class('٣'), BidiClass::AN);
        assert_eq!(bidi_class('\u{0301}'), BidiClass::NSM);
        assert_eq!(bidi_class('\u{2067}'), BidiClass::RLI);
        // Unassigned in the Hebrew block: R by default.
        assert_eq!(bidi_class('\u{05FF}'), BidiClass::R);
    }

    #[test]
    fn miroirs_et_crochets() {
        assert_eq!(mirror('('), Some(')'));
        assert_eq!(mirror('«'), Some('»'));
        assert_eq!(mirror('a'), None);
        assert_eq!(bracket('(').map(|b| b.1), Some(Bracket::Open));
        assert_eq!(bracket(')').map(|b| b.1), Some(Bracket::Close));
        // Canonical equivalence of the angle brackets.
        assert_eq!(
            bracket('\u{2329}').unwrap().0,
            bracket('\u{3009}').unwrap().0
        );
        assert_eq!(
            bracket('\u{232A}').unwrap().0,
            bracket('\u{3008}').unwrap().0
        );
    }
}
