//! Integration tests of width and of consistency with segmentation.

use termira_unicode::{
    char_width, cluster_width, cluster_width_cjk, graphemes, str_width, UNICODE_VERSION,
};

#[test]
fn version_des_tables() {
    assert!(UNICODE_VERSION.0 >= 17);
}

#[test]
fn clusters_courants() {
    let cas: &[(&str, u8)] = &[
        ("a", 1),
        ("é", 1),
        ("e\u{301}", 1),
        ("漢", 2),
        ("😀", 2),
        ("🇫🇷", 2),
        ("👨\u{200D}👩\u{200D}👧\u{200D}👦", 2),
        ("👩🏽\u{200D}🚒", 2),
        ("❤\u{FE0F}", 2),
        ("❤\u{FE0E}", 1),
        ("\u{AC00}", 2),
        ("\u{1100}\u{1161}\u{11A8}", 2),
        ("क्ष", 1),
        ("ก\u{E33}", 1),
        ("\u{200D}", 0),
        ("\u{0}", 0),
    ];
    for &(s, w) in cas {
        assert_eq!(cluster_width(s), w, "{s:?}");
        assert_eq!(graphemes(s).count(), 1, "{s:?}");
    }
}

#[test]
fn ligne_mixte() {
    let s = "ab世界🇫🇷e\u{301}";
    assert_eq!(str_width(s), 2 + 4 + 2 + 1);
    assert_eq!(
        graphemes(s).map(cluster_width).collect::<Vec<_>>(),
        [1, 1, 2, 2, 2, 1]
    );
}

#[test]
fn ambigus_cjk() {
    assert_eq!(cluster_width("Ω"), 1);
    assert_eq!(cluster_width_cjk("Ω"), 2);
    assert_eq!(cluster_width_cjk("世"), 2);
}

#[test]
fn caracteres_seuls() {
    assert_eq!(char_width('a'), 1);
    assert_eq!(char_width('世'), 2);
    assert_eq!(char_width('\u{301}'), 0);
    assert_eq!(char_width('\u{FE0F}'), 0);
}
