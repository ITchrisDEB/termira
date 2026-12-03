//! Bidi tests: hand-written cases (Arabic/Hebrew mixed with Latin, numbers, brackets, isolates) and,
//! optionally, the official suites BidiCharacterTest.txt / BidiTest.txt:
//!
//! ```text
//! UCD_DIR=/tmp/ucd cargo test -p termira-unicode --test bidi -- --ignored
//! ```

use termira_unicode::{
    bidi_reorder, bidi_reorder_clusters, bidi_reorder_with, mirror, reorder_levels, resolve_levels,
    visual_string, BaseDirection, Level,
};

/// Visual string with automatic base direction.
fn vis(s: &str) -> String {
    visual_string(s, BaseDirection::Auto)
}

fn levels(s: &str, base: BaseDirection) -> Vec<u8> {
    resolve_levels(s, base).0.iter().map(|l| l.0).collect()
}

#[test]
fn latin_pur_inchange() {
    let v = bidi_reorder("hello world");
    assert!(v.iter().all(|&(_, l)| l == Level(0)));
    assert_eq!(
        v.iter().map(|&(i, _)| i).collect::<Vec<_>>(),
        (0..11).collect::<Vec<_>>()
    );
    assert_eq!(vis("hello world"), "hello world");
}

#[test]
fn hebreu_pur_inverse() {
    assert_eq!(vis("שלום"), "םולש");
    assert_eq!(resolve_levels("שלום", BaseDirection::Auto).1, Level(1));
}

#[test]
fn arabe_pur_inverse() {
    assert_eq!(vis("سلام"), "مالس");
}

#[test]
fn arabe_avec_latin() {
    // RTL base (first strong character is Arabic): the Latin word keeps its internal order but moves to the left.
    assert_eq!(vis("مرحبا abc"), "abc ابحرم");
    assert_eq!(
        levels("مرحبا abc", BaseDirection::Auto),
        [1, 1, 1, 1, 1, 1, 2, 2, 2]
    );
    // Forced LTR base: Arabic is reversed in place, Latin stays on the left.
    assert_eq!(vis("abc مرحبا"), "abc ابحرم");
    assert_eq!(visual_string("مرحبا abc", BaseDirection::Ltr), "ابحرم abc");
}

#[test]
fn hebreu_avec_latin_et_nombres() {
    // European digits in an RTL context stay in order (level 2).
    assert_eq!(vis("שלום 123"), "123 םולש");
    // Arabic-Indic digits (AN) too.
    assert_eq!(vis("سلام ٣٤٥"), "٣٤٥ مالس");
}

#[test]
fn miroirs_de_parentheses() {
    assert_eq!(mirror('('), Some(')'));
    assert_eq!(mirror('['), Some(']'));
    assert_eq!(mirror('<'), Some('>'));
    assert_eq!(mirror('»'), Some('«'));
    assert_eq!(mirror('x'), None);
    // (שלום): in visual order, the logical opening parenthesis is on the right and mirrored.
    assert_eq!(vis("(שלום)"), "(םולש)");
    // Same with a Latin context: the bracket pair takes the Hebrew direction (N0).
    assert_eq!(vis("a (שלום) b"), "a (םולש) b");
}

#[test]
fn crochets_n0_direction_de_base_rtl() {
    // In an RTL paragraph, “[abc]” between Hebrew: the brackets follow the context, not the Latin.
    let s = "שלום [abc] עולם";
    assert_eq!(visual_string(s, BaseDirection::Rtl), "םלוע [abc] םולש");
}

#[test]
fn nombres_et_separateurs() {
    // EN + CS + EN stays a single number in the RTL context.
    assert_eq!(vis("שלום 1,234"), "1,234 םולש");
    // Currency sign stuck to the number (W5).
    assert_eq!(vis("שלום $50"), "$50 םולש");
}

#[test]
fn isolats_et_imbrications() {
    // RLI ... PDI isolates the Hebrew from the rest; the base direction is LTR.
    let s = "abc \u{2067}שלום\u{2069} def";
    let v = vis(s);
    // Isolate marks (invisible) are not removed by X9: they stay in place.
    assert_eq!(v, "abc \u{2067}םולש\u{2069} def");
    // Embedding explicite RLE ... PDF.
    assert_eq!(
        levels("a\u{202B}b\u{202C}", BaseDirection::Ltr),
        [0, 0, 2, 2]
    );
    // LRO forces left-to-right order: Hebrew is not reversed.
    assert_eq!(
        visual_string("\u{202D}שלום\u{202C}", BaseDirection::Ltr),
        "שלום"
    );
    // FSI resolves according to its first strong character.
    assert_eq!(
        levels("\u{2068}שלום\u{2069}", BaseDirection::Ltr),
        [0, 1, 1, 1, 1, 0]
    );
}

#[test]
fn espaces_finaux_l1() {
    // Whitespace at the end of the line takes the base level (L1).
    let v = bidi_reorder_with("abc  ", BaseDirection::Rtl);
    assert!(v.iter().any(|&(_, l)| l == Level(1)));
    let (levels, _) = resolve_levels("שלום  ", BaseDirection::Ltr);
    assert_eq!(levels.len(), 6);
    let order = bidi_reorder_with("שלום  ", BaseDirection::Ltr);
    // The trailing space stays on the right.
    assert_eq!(order.last().map(|&(i, _)| i), Some(9));
}

#[test]
fn niveaux_par_cluster() {
    // The combining mark stays attached to its letter: ordering is by cluster.
    let s = "שָלום"; // shin + qamats + lamed, vav, mem finale
    let v = bidi_reorder_clusters(s, BaseDirection::Auto);
    assert_eq!(v.len(), 4);
    assert_eq!(v.last().map(|&(i, _)| i), Some(0)); // the first logical cluster is displayed on the right
    assert!(v.iter().all(|&(_, l)| l == Level(1)));
    // A flag (two characters) is a single cluster.
    assert_eq!(bidi_reorder_clusters("🇫🇷a", BaseDirection::Ltr).len(), 2);
}

#[test]
fn reorder_levels_exemples_uax9() {
    // Levels 0 0 1 1 1 0: the middle segment is reversed.
    let lv = [0, 0, 1, 1, 1, 0].map(Level);
    assert_eq!(reorder_levels(&lv), [0, 1, 4, 3, 2, 5]);
    // Imbrication 0 1 2 2 1 0.
    let lv = [0, 1, 2, 2, 1, 0].map(Level);
    assert_eq!(reorder_levels(&lv), [0, 4, 2, 3, 1, 5]);
}

#[test]
fn texte_vide_et_neutre() {
    assert!(bidi_reorder("").is_empty());
    assert_eq!(vis("123 456"), "123 456");
    assert_eq!(resolve_levels("   ", BaseDirection::Auto).1, Level(0));
}

// ---------------------------------------------------------------------------------------------
// Official suites (they need the UCD files, hence `#[ignore]`).
// ---------------------------------------------------------------------------------------------

fn ucd_file(name: &str) -> Option<String> {
    let dir = std::env::var("UCD_DIR").ok()?;
    std::fs::read_to_string(std::path::Path::new(&dir).join(name)).ok()
}

/// Compares levels (after L1) and visual order from a text and a direction.
/// `expected_levels`: `None` = `x` (character removed by X9). Returns a message on mismatch.
fn check(
    text: &str,
    base: BaseDirection,
    para: u8,
    exp_levels: &[Option<u8>],
    exp_order: &[usize],
) -> Option<String> {
    let (_, got_para) = resolve_levels(text, base);
    if got_para.0 != para {
        return Some(format!(
            "paragraph level {} instead of {para}",
            got_para.0
        ));
    }
    let visual = bidi_reorder_with(text, base);
    let offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut got_levels = vec![None; offsets.len()];
    let mut got_order = Vec::new();
    for &(off, lvl) in &visual {
        let idx = offsets.iter().position(|&o| o == off).unwrap();
        got_levels[idx] = Some(lvl.0);
        if exp_levels[idx].is_some() {
            got_order.push(idx);
        }
    }
    for (i, e) in exp_levels.iter().enumerate() {
        if e.is_some() && *e != got_levels[i] {
            return Some(format!("levels {got_levels:?} instead of {exp_levels:?}"));
        }
    }
    (got_order != exp_order).then(|| format!("order {got_order:?} instead of {exp_order:?}"))
}

#[test]
#[ignore = "requires UCD_DIR with BidiCharacterTest.txt"]
fn bidi_character_test_officiel() {
    let Some(data) = ucd_file("BidiCharacterTest.txt") else {
        return;
    };
    let (mut total, mut fails) = (0, 0);
    for line in data
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        let f: Vec<&str> = line.split(';').collect();
        let text: String = f[0]
            .split_whitespace()
            .map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap())
            .collect();
        let base = match f[1] {
            "0" => BaseDirection::Ltr,
            "1" => BaseDirection::Rtl,
            _ => BaseDirection::Auto,
        };
        let para: u8 = f[2].parse().unwrap();
        let lv: Vec<Option<u8>> = f[3].split_whitespace().map(|x| x.parse().ok()).collect();
        let order: Vec<usize> = f[4]
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        total += 1;
        if let Some(msg) = check(&text, base, para, &lv, &order) {
            fails += 1;
            if fails <= 10 {
                eprintln!("FAIL {line}\n  {msg}");
            }
        }
    }
    assert_eq!(fails, 0, "{fails} failures out of {total}");
}

#[test]
#[ignore = "requires UCD_DIR with BidiTest.txt"]
fn bidi_test_officiel() {
    let Some(data) = ucd_file("BidiTest.txt") else {
        return;
    };
    let rep = |c: &str| match c {
        "L" => 'a',
        "R" => 'א',
        "AL" => 'ع',
        "EN" => '1',
        "ES" => '+',
        "ET" => '$',
        "AN" => '٣',
        "CS" => ',',
        "NSM" => '\u{300}',
        "BN" => '\u{200B}',
        "B" => '\u{2029}',
        "S" => '\t',
        "WS" => ' ',
        "ON" => '!',
        "LRE" => '\u{202A}',
        "LRO" => '\u{202D}',
        "RLE" => '\u{202B}',
        "RLO" => '\u{202E}',
        "PDF" => '\u{202C}',
        "LRI" => '\u{2066}',
        "RLI" => '\u{2067}',
        "FSI" => '\u{2068}',
        "PDI" => '\u{2069}',
        other => panic!("class {other}"),
    };
    let (mut lv, mut order): (Vec<Option<u8>>, Vec<usize>) = (vec![], vec![]);
    let (mut total, mut fails) = (0, 0);
    for line in data.lines() {
        if let Some(r) = line.strip_prefix("@Levels:") {
            lv = r.split_whitespace().map(|x| x.parse().ok()).collect();
        } else if let Some(r) = line.strip_prefix("@Reorder:") {
            order = r.split_whitespace().map(|x| x.parse().unwrap()).collect();
        } else if !line.starts_with('#') && !line.trim().is_empty() && !line.starts_with('@') {
            let (classes, bits) = line.split_once(';').unwrap();
            let bits = u32::from_str_radix(bits.trim(), 16).unwrap();
            let text: String = classes.split_whitespace().map(rep).collect();
            for (bit, base, para) in [
                (1, BaseDirection::Auto, None),
                (2, BaseDirection::Ltr, Some(0)),
                (4, BaseDirection::Rtl, Some(1)),
            ] {
                if bits & bit == 0 {
                    continue;
                }
                total += 1;
                let para = para.unwrap_or_else(|| resolve_levels(&text, BaseDirection::Auto).1 .0);
                if let Some(msg) = check(&text, base, para, &lv, &order) {
                    fails += 1;
                    if fails <= 10 {
                        eprintln!("FAIL [{classes}] base {base:?}\n  {msg}");
                    }
                }
            }
        }
    }
    assert_eq!(fails, 0, "{fails} failures out of {total}");
}
