//! Segmentation tests: official cases from GraphemeBreakTest.txt (Unicode of the tables' version)
//! and hand-written cases.

use termira_unicode::{grapheme_indices, graphemes};

#[path = "data/grapheme_break_cases.rs"]
mod cases;

/// Decodes an official case (`/ 0020 x 0308 / ...`) into (text, expected breaks in bytes).
fn decode(case: &str) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut cuts = Vec::new();
    for tok in case.split_whitespace() {
        match tok {
            "/" => cuts.push(text.len()),
            "x" => {}
            hex => text.push(char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap()),
        }
    }
    (text, cuts)
}

#[test]
fn cas_officiels_graphemebreaktest() {
    assert!(cases::CASES.len() > 700);
    for case in cases::CASES {
        let (text, cuts) = decode(case);
        let got: Vec<usize> = grapheme_indices(&text)
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        // `cuts` contains 0 (start) and the end; `got` does too.
        assert_eq!(got, cuts, "cas {case}");
        let joined: String = graphemes(&text).collect();
        assert_eq!(joined, text);
    }
}

#[test]
fn famille_emoji_zwj() {
    let famille = "👨\u{200D}👩\u{200D}👧\u{200D}👦";
    assert_eq!(graphemes(famille).count(), 1);
    let texte = format!("a{famille}b");
    assert_eq!(graphemes(&texte).collect::<Vec<_>>(), ["a", famille, "b"]);
    // Emoji + skin-tone modifier + ZWJ + emoji.
    let pompier = "👩🏽\u{200D}🚒";
    assert_eq!(graphemes(pompier).count(), 1);
    // VS16 then ZWJ (rainbow flag).
    assert_eq!(graphemes("🏳\u{FE0F}\u{200D}🌈").count(), 1);
}

#[test]
fn drapeaux_indicateurs_regionaux() {
    assert_eq!(graphemes("🇫🇷🇩🇪🇯🇵").collect::<Vec<_>>(), ["🇫🇷", "🇩🇪", "🇯🇵"]);
    assert_eq!(graphemes("🇫🇷🇩").count(), 2);
    assert_eq!(graphemes("a🇫").count(), 2);
}

#[test]
fn hangul() {
    // Conjoining jamo L V T = one syllable.
    assert_eq!(graphemes("\u{1112}\u{1161}\u{11AB}").count(), 1);
    // Precomposed syllable LV + T.
    assert_eq!(graphemes("\u{AC00}\u{11A8}").count(), 1);
    // Two precomposed syllables.
    assert_eq!(graphemes("한글").count(), 2);
    // T then L: break.
    assert_eq!(graphemes("\u{11AB}\u{1100}").count(), 2);
}

#[test]
fn devanagari_conjoints_gb9c() {
    // क + virama + ष: a single cluster (conjunct, Unicode 15.1+).
    assert_eq!(graphemes("क्ष").count(), 1);
    // Three consonants joined by two viramas: still one cluster.
    assert_eq!(graphemes("क्ष्म").count(), 1);
    // Without a virama: two clusters.
    assert_eq!(graphemes("कष").count(), 2);
    // “नमस्ते”: न, म, स्ते (स + virama + त + vowel sign e).
    assert_eq!(graphemes("नमस्ते").collect::<Vec<_>>(), ["न", "म", "स्ते"]);
    // Bengali and Gujarati follow the same rule.
    assert_eq!(graphemes("ক্ষ").count(), 1);
    assert_eq!(graphemes("ક્ષ").count(), 1);
}

#[test]
fn prepend_et_marques_despacement() {
    // Prepend (Arabic number sign) bound to what follows.
    assert_eq!(graphemes("\u{0600}1").count(), 1);
    // Spacing mark: bound to the preceding consonant.
    assert_eq!(graphemes("का").count(), 1);
}

#[test]
fn controles_et_crlf() {
    assert_eq!(graphemes("\r\n").count(), 1);
    assert_eq!(graphemes("\n\n").count(), 2);
    assert_eq!(graphemes("\t\u{301}").count(), 2); // no combining mark on a control
    assert_eq!(graphemes("e\u{301}\u{302}\u{303}").count(), 1);
}

#[test]
fn decalages_en_octets() {
    let s = "é🇫🇷x";
    let v: Vec<_> = grapheme_indices(s).collect();
    assert_eq!(v, [(0, "é"), (2, "🇫🇷"), (10, "x")]);
}
