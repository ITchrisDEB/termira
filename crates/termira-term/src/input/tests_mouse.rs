//! Mouse (X10, UTF-8, SGR, SGR-pixels) and secure paste.

use super::tests_kitty::{AL, C, NO, S};
use super::*;
use Button::{Left, Middle, Right};
use MouseEvent::*;

const CLICK: TermMode = TermMode::MOUSE_REPORT_CLICK;
const DRAG: TermMode = TermMode::MOUSE_DRAG;
const ANY: TermMode = TermMode::MOUSE_MOTION;
const SGR: TermMode = TermMode::SGR_MOUSE;
const UTF: TermMode = TermMode::UTF8_MOUSE;
const PIX: TermMode = TermMode::SGR_PIXEL_MOUSE;
const X10: TermMode = TermMode::MOUSE_X10;

type LegacyCase = (MouseEvent, usize, usize, u8, TermMode, Option<[u8; 3]>);

fn enc(ev: MouseEvent, col: usize, row: usize, mods: u8, mode: TermMode) -> Option<Vec<u8>> {
    encode_mouse(ev, col, row, Mods(mods), mode)
}
fn s(b: Option<Vec<u8>>) -> String {
    b.map(|v| String::from_utf8_lossy(&v).replace('\x1b', "\\e"))
        .unwrap_or_else(|| "<rien>".into())
}

#[test]
fn legacy_format() {
    let cases: &[LegacyCase] = &[
        (Press(Left), 0, 0, NO, CLICK, Some([32, 33, 33])),
        (Press(Middle), 0, 0, NO, CLICK, Some([33, 33, 33])),
        (Press(Right), 0, 0, NO, CLICK, Some([34, 33, 33])),
        (Release(Left), 0, 0, NO, CLICK, Some([35, 33, 33])),
        (Release(Right), 0, 0, NO, CLICK, Some([35, 33, 33])),
        (Press(Middle), 4, 2, NO, CLICK, Some([33, 37, 35])),
        (Press(Left), 0, 0, S, CLICK, Some([36, 33, 33])),
        (Press(Left), 0, 0, AL, CLICK, Some([40, 33, 33])),
        (Press(Left), 0, 0, C, CLICK, Some([48, 33, 33])),
        (Press(Left), 0, 0, S | AL | C, CLICK, Some([60, 33, 33])),
        (WheelUp, 0, 0, NO, CLICK, Some([96, 33, 33])),
        (WheelDown, 0, 0, NO, CLICK, Some([97, 33, 33])),
        (WheelLeft, 0, 0, NO, CLICK, Some([98, 33, 33])),
        (WheelRight, 0, 0, NO, CLICK, Some([99, 33, 33])),
        (WheelUp, 0, 0, C, CLICK, Some([112, 33, 33])),
        (Press(Left), 222, 222, NO, CLICK, Some([32, 255, 255])),
        (Press(Left), 223, 0, NO, CLICK, None),
        (Press(Left), 0, 223, NO, CLICK, None),
        (Motion(Some(Left)), 0, 0, NO, DRAG, Some([64, 33, 33])),
        (Motion(Some(Right)), 1, 1, NO, DRAG, Some([66, 34, 34])),
        (Motion(Some(Left)), 0, 0, NO, ANY, Some([64, 33, 33])),
        (Motion(None), 0, 0, NO, ANY, Some([67, 33, 33])),
        (Motion(None), 0, 0, C, ANY, Some([83, 33, 33])),
        (Motion(Some(Left)), 0, 0, NO, CLICK, None),
        (Motion(None), 0, 0, NO, DRAG, None),
        (Motion(None), 0, 0, NO, CLICK, None),
        (Press(Left), 0, 0, NO, TermMode::NONE, None),
        (WheelUp, 0, 0, NO, TermMode::NONE, None),
    ];
    for (i, (ev, c, r, m, mode, want)) in cases.iter().enumerate() {
        let got = enc(*ev, *c, *r, *m, *mode);
        let want = want.map(|w| [b"\x1b[M".as_slice(), &w].concat());
        assert_eq!(got, want, "cas {i}: {ev:?} ({c},{r})");
    }
}

#[test]
fn x10_mode_only_presses_without_modifiers() {
    assert_eq!(
        enc(Press(Left), 0, 0, NO, X10).unwrap(),
        [0x1b, b'[', b'M', 32, 33, 33]
    );
    assert_eq!(
        enc(Press(Left), 0, 0, S | AL | C, X10).unwrap(),
        [0x1b, b'[', b'M', 32, 33, 33]
    );
    assert_eq!(
        enc(Press(Right), 9, 4, NO, X10).unwrap(),
        [0x1b, b'[', b'M', 34, 42, 37]
    );
    assert_eq!(enc(Release(Left), 0, 0, NO, X10), None);
    assert_eq!(enc(Motion(Some(Left)), 0, 0, NO, X10), None);
    assert_eq!(enc(Motion(None), 0, 0, NO, X10), None);
    assert_eq!(enc(WheelUp, 0, 0, NO, X10), None);
}

#[test]
fn utf8_format() {
    let m = CLICK | UTF;
    assert_eq!(enc(Press(Left), 0, 0, NO, m).unwrap(), b"\x1b[M !!");
    // 94 + 33 = 127: still one byte; 95 + 33 = 128: two bytes.
    assert_eq!(enc(Press(Left), 94, 0, NO, m).unwrap(), b"\x1b[M \x7f!");
    assert_eq!(enc(Press(Left), 95, 0, NO, m).unwrap(), b"\x1b[M \xc2\x80!");
    assert_eq!(
        enc(Press(Left), 100, 3, NO, m).unwrap(),
        b"\x1b[M \xc2\x85$"
    );
    assert_eq!(
        enc(Press(Left), 0, 2000, NO, m).unwrap(),
        [b"\x1b[M !".as_slice(), "\u{7f1}".as_bytes()].concat()
    );
    assert_eq!(
        enc(Press(Left), 2014, 0, NO, m).unwrap(),
        [b"\x1b[M ".as_slice(), "\u{7ff}".as_bytes(), b"!"].concat()
    );
    assert_eq!(enc(Press(Left), 2015, 0, NO, m), None);
    assert_eq!(enc(Release(Left), 0, 0, NO, m).unwrap(), b"\x1b[M#!!");
    assert_eq!(enc(WheelUp, 0, 0, NO, m).unwrap(), b"\x1b[M`!!");
}

#[test]
fn sgr_format() {
    let m = CLICK | SGR;
    let cases: &[(MouseEvent, usize, usize, u8, &str)] = &[
        (Press(Left), 4, 2, NO, "\\e[<0;5;3M"),
        (Release(Left), 4, 2, NO, "\\e[<0;5;3m"),
        (Press(Middle), 0, 0, NO, "\\e[<1;1;1M"),
        (Release(Middle), 0, 0, NO, "\\e[<1;1;1m"),
        (Press(Right), 0, 0, NO, "\\e[<2;1;1M"),
        (Release(Right), 0, 0, NO, "\\e[<2;1;1m"),
        (WheelUp, 0, 0, C, "\\e[<80;1;1M"),
        (WheelUp, 0, 0, NO, "\\e[<64;1;1M"),
        (WheelDown, 0, 0, NO, "\\e[<65;1;1M"),
        (WheelLeft, 0, 0, NO, "\\e[<66;1;1M"),
        (WheelRight, 0, 0, NO, "\\e[<67;1;1M"),
        (Press(Left), 0, 0, S, "\\e[<4;1;1M"),
        (Press(Left), 0, 0, AL, "\\e[<8;1;1M"),
        (Press(Middle), 0, 0, S | AL | C, "\\e[<29;1;1M"),
        (Press(Left), 999, 999, NO, "\\e[<0;1000;1000M"),
        (Press(Left), 223, 300, NO, "\\e[<0;224;301M"),
    ];
    for (i, (ev, c, r, mo, want)) in cases.iter().enumerate() {
        assert_eq!(s(enc(*ev, *c, *r, *mo, m)), *want, "cas {i}");
    }
    let drag = DRAG | SGR;
    assert_eq!(s(enc(Motion(Some(Left)), 0, 0, NO, drag)), "\\e[<32;1;1M");
    assert_eq!(s(enc(Motion(Some(Right)), 2, 1, NO, drag)), "\\e[<34;3;2M");
    assert_eq!(s(enc(Motion(None), 0, 0, NO, drag)), "<rien>");
    let any = ANY | SGR;
    assert_eq!(s(enc(Motion(None), 0, 0, NO, any)), "\\e[<35;1;1M");
    assert_eq!(s(enc(Motion(None), 5, 6, C, any)), "\\e[<51;6;7M");
    assert_eq!(s(enc(Motion(Some(Middle)), 0, 0, S, any)), "\\e[<37;1;1M");
}

#[test]
fn sgr_pixels_format() {
    let m = CLICK | PIX;
    let at = |ev, px: Option<(i32, i32)>, mods: u8, mode| {
        s(encode_mouse_at(
            ev,
            MousePos {
                col: 4,
                row: 2,
                pixel: px,
            },
            Mods(mods),
            mode,
        ))
    };
    assert_eq!(at(Press(Left), Some((123, 45)), NO, m), "\\e[<0;123;45M");
    assert_eq!(at(Release(Left), Some((123, 45)), NO, m), "\\e[<0;123;45m");
    assert_eq!(at(Press(Right), Some((0, 0)), C, m), "\\e[<18;0;0M");
    assert_eq!(at(WheelUp, Some((7, 8)), NO, m), "\\e[<64;7;8M");
    assert_eq!(at(WheelLeft, Some((7, 8)), NO, m), "\\e[<66;7;8M");
    assert_eq!(at(Press(Left), Some((-3, 12)), NO, m), "\\e[<0;-3;12M");
    assert_eq!(
        at(Motion(Some(Left)), Some((10, 20)), NO, DRAG | PIX),
        "\\e[<32;10;20M"
    );
    assert_eq!(
        at(Motion(None), Some((10, 20)), NO, ANY | PIX),
        "\\e[<35;10;20M"
    );
    // Without pixels: fall back to cells.
    assert_eq!(at(Press(Left), None, NO, m), "\\e[<0;5;3M");
    // Pixels are ignored outside mode 1016.
    assert_eq!(
        at(Press(Left), Some((123, 45)), NO, CLICK | SGR),
        "\\e[<0;5;3M"
    );
    assert_eq!(
        at(Press(Left), Some((123, 45)), NO, TermMode::NONE),
        "<rien>"
    );
}

#[test]
fn which_events_are_wanted() {
    assert!(!mouse_wanted(Press(Left), TermMode::NONE));
    assert!(mouse_wanted(Press(Left), CLICK));
    assert!(mouse_wanted(Release(Left), CLICK));
    assert!(mouse_wanted(WheelLeft, CLICK));
    assert!(!mouse_wanted(Motion(Some(Left)), CLICK));
    assert!(mouse_wanted(Motion(Some(Left)), DRAG));
    assert!(!mouse_wanted(Motion(None), DRAG));
    assert!(mouse_wanted(Motion(None), ANY));
    assert!(mouse_wanted(Motion(Some(Left)), ANY));
    assert!(mouse_wanted(Press(Right), X10));
    assert!(!mouse_wanted(Release(Right), X10));
    assert!(!mouse_wanted(WheelUp, X10));
}

// ---------------------------------------------------------------- paste

const BRACKET: TermMode = TermMode::BRACKETED_PASTE;

fn paste(text: &str, mode: TermMode) -> (String, PasteWarning) {
    let p = sanitize_paste(text, mode);
    (
        String::from_utf8_lossy(&p.bytes).replace('\x1b', "\\e"),
        p.warning,
    )
}

#[test]
fn paste_brackets_and_newlines() {
    assert_eq!(paste("abc", BRACKET).0, "\\e[200~abc\\e[201~");
    assert_eq!(paste("abc", TermMode::NONE).0, "abc");
    assert_eq!(paste("a\nb", BRACKET).0, "\\e[200~a\rb\\e[201~");
    assert_eq!(paste("a\r\nb", TermMode::NONE).0, "a\rb");
    assert_eq!(paste("a\rb", TermMode::NONE).0, "a\rb");
    assert_eq!(paste("x\r\ny", TermMode::NONE).0, "x\ry");
    assert_eq!(paste("a\n\nb", TermMode::NONE).0, "a\r\rb");
    assert_eq!(paste("", BRACKET).0, "\\e[200~\\e[201~");
    assert_eq!(paste("", TermMode::NONE).0, "");
    assert_eq!(
        paste("é 日本 😀\t!", BRACKET).0,
        "\\e[200~é 日本 😀\t!\\e[201~"
    );
}

#[test]
fn paste_neutralises_escapes_and_controls() {
    let (out, w) = paste("a\nb\x1b[201~c", BRACKET);
    assert_eq!(out, "\\e[200~a\rb[201~c\\e[201~");
    assert!(w.had_paste_end_marker);
    assert_eq!(w.removed_escapes, 1);
    assert_eq!(w.removed_controls, 1);
    assert!(w.is_suspicious());
    assert!(!w.multiline_unbracketed);

    assert_eq!(paste("a\u{3}b", BRACKET).0, "\\e[200~ab\\e[201~");
    assert_eq!(paste("a\u{3}b", TermMode::NONE).0, "ab");
    assert_eq!(paste("a\u{0}b\u{8}c\u{7}d", TermMode::NONE).0, "abcd");
    assert_eq!(paste("a\x7fb", TermMode::NONE).0, "ab");
    assert_eq!(paste("a\u{9b}31mb", TermMode::NONE).0, "a31mb");
    assert_eq!(paste("a\u{85}b\u{9d}c", TermMode::NONE).0, "abc");
    assert_eq!(paste("a\tb", TermMode::NONE).0, "a\tb");
    assert_eq!(paste("\x1b\x1b\x1b", BRACKET).1.removed_escapes, 3);
    assert!(!paste("\x1b[201~", TermMode::NONE).1.multiline_unbracketed);
    assert_eq!(
        paste("a\x1b]52;c;AAAA\x07b", BRACKET).0,
        "\\e[200~a]52;c;AAAAb\\e[201~"
    );
}

#[test]
fn paste_warnings() {
    assert!(!paste("plain text", BRACKET).1.is_suspicious());
    assert!(!paste("plain text", TermMode::NONE).1.is_suspicious());
    assert!(!paste("one line\n", TermMode::NONE).1.multiline_unbracketed);
    assert!(paste("l1\nl2", TermMode::NONE).1.multiline_unbracketed);
    assert!(
        paste("l1\r\nl2\r\n", TermMode::NONE)
            .1
            .multiline_unbracketed
    );
    assert!(!paste("l1\nl2", BRACKET).1.multiline_unbracketed);
    assert!(paste("l1\nl2", TermMode::NONE).1.is_suspicious());
    assert!(!paste("tab\there", BRACKET).1.is_suspicious());
    let w = paste("\u{1}\u{2}", BRACKET).1;
    assert_eq!(w.removed_controls, 2);
    assert_eq!(w.removed_escapes, 0);
    assert!(!w.had_paste_end_marker);
}

#[test]
fn paste_bytes_matches_sanitize() {
    let t = "x\ny\x1bz";
    assert_eq!(paste_bytes(t, BRACKET), sanitize_paste(t, BRACKET).bytes);
    assert_eq!(
        paste_bytes("a\nb\x1b[201~c", BRACKET),
        b"\x1b[200~a\rb[201~c\x1b[201~"
    );
}
