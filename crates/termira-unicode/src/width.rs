//! Display width in terminal cells (East Asian Width, emoji, VS15/VS16, combining marks).
//!
//! Convention (that of modern terminals): a cluster occupies 0, 1, or 2 cells; the width
//! is that of the first character of nonzero width (the “base”), adjusted by:
//!
//! * VS16 (U+FE0F) on an `Emoji` base: 2 cells; VS15 (U+FE0E) on a wide emoji base: 1;
//! * regional indicators: 2 (a pair or an isolated indicator);
//! * a ZWJ sequence ending in a pictograph, or an emoji base followed by a skin-tone modifier: 2;
//! * combining marks (Mn, Me), formats (Cf), controls, ignorables: 0; Hangul syllables and leading jamo: 2.

use crate::grapheme::{gcb, props};
use crate::tables::lookup;
use crate::tables::width::WIDTH;

const WIDE: u8 = 2;
const AMBIGUOUS: u8 = 3;
const EMOJI: u8 = 4;

#[inline]
fn raw(c: char) -> u8 {
    if (' '..'\u{7f}').contains(&c) {
        // Printable ASCII case: narrow, with Emoji for `#`, `*`, and the digits.
        return 1 | if matches!(c, '#' | '*' | '0'..='9') {
            EMOJI
        } else {
            0
        };
    }
    // Prepended concatenation marks (Arabic, Syriac, Kaithi numbers) and katakana halfwidth marks: they have a
    // visible form and occupy one cell (wcwidth width, measured by ucs-detect), although their category is Cf or Extend.
    if matches!(c, '\u{0600}'..='\u{0605}' | '\u{06DD}' | '\u{070F}' | '\u{0890}' | '\u{0891}' | '\u{08E2}' | '\u{FF9E}' | '\u{FF9F}' | '\u{110BD}' | '\u{110CD}') {
        return 1;
    }
    lookup(WIDTH, c, 1)
}

/// Width of a single character (ambiguous = 1). Controls and combining marks are 0.
pub fn char_width(c: char) -> u8 {
    // Regional indicator: 2 cells from the first one (the pair stays at 2), like an incomplete flag displayed alone.
    if ('\u{1F1E6}'..='\u{1F1FF}').contains(&c) {
        return 2;
    }
    match raw(c) & 3 {
        WIDE => 2,
        0 => 0,
        _ => 1,
    }
}

fn cluster_width_impl(cluster: &str, ambiguous_wide: bool) -> u8 {
    let mut base: Option<u8> = None;
    let (mut vs15, mut vs16, mut ri, mut modifier, mut zwj_pict) =
        (false, false, false, false, false);
    let mut after_zwj = false;
    for c in cluster.chars() {
        let r = raw(c);
        let p = props(c);
        match c {
            '\u{FE0E}' => vs15 = true,
            '\u{FE0F}' => vs16 = true,
            '\u{1F3FB}'..='\u{1F3FF}' if base.is_some() => modifier = true,
            _ => {}
        }
        if p.gcb == gcb::RI {
            ri = true;
        }
        if after_zwj && p.ext_pict {
            zwj_pict = true;
        }
        after_zwj = p.gcb == gcb::ZWJ;
        if base.is_none() && r & 3 != 0 {
            base = Some(r);
        } else if base.is_none() && ('\u{1F3FB}'..='\u{1F3FF}').contains(&c) {
            // Isolated skin-tone modifier: a pictograph in its own right, wide (as ucs-detect measures it).
            base = Some(WIDE | EMOJI);
        }
    }
    let Some(b) = base else { return 0 };
    let class = b & 3;
    let mut w: u8 = match class {
        WIDE => 2,
        AMBIGUOUS if ambiguous_wide => 2,
        _ => 1,
    };
    let emoji = b & EMOJI != 0;
    if ri || zwj_pict || (emoji && (vs16 || modifier)) {
        w = 2;
    } else if vs15 && emoji && class == WIDE {
        w = 1;
    }
    w
}

/// Width in cells (0, 1, or 2) of a grapheme cluster; ambiguous characters count as 1.
/// An empty string, a control, or an isolated combining mark counts as 0.
pub fn cluster_width(cluster: &str) -> u8 {
    if let [b] = cluster.as_bytes() {
        if (0x20..0x7f).contains(b) {
            return 1;
        }
    }
    cluster_width_impl(cluster, false)
}

/// Like [`cluster_width`], with East Asian “Ambiguous” characters counted as 2 (CJK locales).
pub fn cluster_width_cjk(cluster: &str) -> u8 {
    cluster_width_impl(cluster, true)
}

/// Total width of a string: sum of the widths of its clusters.
pub fn str_width(s: &str) -> usize {
    crate::grapheme::graphemes(s)
        .map(|g| cluster_width(g) as usize)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modificateur_de_teinte_isole_est_large() {
        for c in '\u{1F3FB}'..='\u{1F3FF}' {
            assert_eq!(cluster_width(&c.to_string()), 2, "{c:?}");
        }
        assert_eq!(cluster_width("\u{1F44D}\u{1F3FD}"), 2);
    }

    #[test]
    fn ascii_et_controles() {
        assert_eq!(cluster_width("a"), 1);
        assert_eq!(cluster_width(" "), 1);
        assert_eq!(cluster_width("\n"), 0);
        assert_eq!(cluster_width("\u{7f}"), 0);
        assert_eq!(cluster_width(""), 0);
        assert_eq!(char_width('\u{AD}'), 1);
    }

    #[test]
    fn cjk_et_demi_largeur() {
        assert_eq!(cluster_width("世"), 2);
        assert_eq!(cluster_width("Ａ"), 2); // pleine chasse
        assert_eq!(cluster_width("ｱ"), 1); // demi-chasse
        assert_eq!(cluster_width("한"), 2);
    }

    #[test]
    fn ambigus() {
        assert_eq!(cluster_width("±"), 1);
        assert_eq!(cluster_width_cjk("±"), 2);
        assert_eq!(cluster_width_cjk("a"), 1);
    }

    #[test]
    fn combinants() {
        assert_eq!(cluster_width("e\u{301}"), 1);
        assert_eq!(cluster_width("\u{301}"), 0);
        assert_eq!(cluster_width("\u{200B}"), 0);
        assert_eq!(cluster_width("世\u{301}"), 2);
    }

    #[test]
    fn emoji_et_selecteurs() {
        assert_eq!(cluster_width("😀"), 2);
        assert_eq!(cluster_width("❤"), 1); // text presentation by default
        assert_eq!(cluster_width("❤\u{FE0F}"), 2);
        assert_eq!(cluster_width("😀\u{FE0E}"), 1);
        assert_eq!(cluster_width("1\u{FE0F}\u{20E3}"), 2); // keycap
        assert_eq!(cluster_width("☝🏻"), 2);
        assert_eq!(cluster_width("👍🏽"), 2);
        assert_eq!(cluster_width("👨\u{200D}👩\u{200D}👧\u{200D}👦"), 2);
        assert_eq!(cluster_width("🏳\u{FE0F}\u{200D}🌈"), 2);
        assert_eq!(cluster_width("❤\u{200D}🔥"), 2);
    }

    #[test]
    fn drapeaux() {
        assert_eq!(cluster_width("🇫🇷"), 2);
        assert_eq!(cluster_width("🇫"), 2);
    }

    #[test]
    fn hangul() {
        assert_eq!(cluster_width("\u{1100}\u{1161}\u{11A8}"), 2); // jamo L V T
        assert_eq!(cluster_width("\u{AC01}"), 2); // syllabe LVT
        assert_eq!(cluster_width("\u{1161}"), 1); // isolated jamo vowel
        assert_eq!(cluster_width("\u{1160}"), 0); // remplisseur (Default_Ignorable)
    }

    #[test]
    fn indic_et_prepend() {
        assert_eq!(cluster_width("क्ष"), 1);
        assert_eq!(cluster_width("\u{0600}1"), 1); // Prepend nul + chiffre
        assert_eq!(str_width("a世\u{301}🇫🇷"), 5);
    }
}
