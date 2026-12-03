//! Case table for the Kitty keyboard protocol, derived from its public specification
//! (examples from the document and the rules of each flag).

use super::*;

pub(super) const D: u8 = 1; // disambiguate
pub(super) const E: u8 = 2; // report event types
pub(super) const A: u8 = 4; // report alternate keys
pub(super) const R: u8 = 8; // report all keys as escape codes
pub(super) const T: u8 = 16; // report associated text

pub(super) const NO: u8 = 0;
pub(super) const C: u8 = Mods::CTRL;
pub(super) const S: u8 = Mods::SHIFT;
pub(super) const AL: u8 = Mods::ALT;
pub(super) const SU: u8 = Mods::SUPER;
pub(super) const HY: u8 = Mods::HYPER;
pub(super) const ME: u8 = Mods::META;
pub(super) const CAPS: u8 = Mods::CAPS_LOCK;
pub(super) const NUM: u8 = Mods::NUM_LOCK;

pub(super) fn kmode(flags: u8) -> TermMode {
    use crate::vte::ansi::KeyboardModes;
    TermMode::from(KeyboardModes::from_bits_truncate(flags))
}

pub(super) fn txt(s: &str) -> Key {
    Key::Text(s.into())
}
pub(super) fn nm(n: Named) -> Key {
    Key::Named(n)
}
pub(super) fn kp(k: Keypad) -> Key {
    Key::Named(Named::Keypad(k))
}

pub(super) fn show(b: Option<Vec<u8>>) -> String {
    match b {
        None => "<rien>".into(),
        Some(v) => String::from_utf8_lossy(&v).replace('\x1b', "\\e"),
    }
}

fn run(flags: u8, key: Key, mods: u8, action: KeyAction) -> String {
    show(encode_key_event(
        &KeyEvent::new(key, Mods(mods)).with_action(action),
        kmode(flags),
    ))
}

type Case = (u8, Key, u8, KeyAction, &'static str);
use KeyAction::{Press as P, Release as Rel, Repeat as Rep};

fn check(cases: &[Case]) {
    let mut bad = Vec::new();
    for (i, (flags, key, mods, action, want)) in cases.iter().enumerate() {
        let got = run(*flags, key.clone(), *mods, *action);
        if got != *want {
            bad.push(format!("case {i} ({flags:#x} {key:?} mods {mods:#x} {action:?}): expected {want}, got {got}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn disambiguate_text_and_modifiers() {
    check(&[
        (D, txt("a"), NO, P, "a"),
        (D, txt("a"), C, P, "\\e[97;5u"),
        (D, txt("a"), AL, P, "\\e[97;3u"),
        (D, txt("a"), C | AL, P, "\\e[97;7u"),
        (D, txt("a"), SU, P, "\\e[97;9u"),
        (D, txt("A"), S, P, "A"),
        (D, txt("A"), S | C, P, "\\e[97;6u"),
        (D, txt("A"), S | AL, P, "\\e[97;4u"),
        (D, txt("a"), C | AL | S, P, "\\e[97;8u"),
        (D, txt("a"), HY, P, "\\e[97;17u"),
        (D, txt("a"), ME, P, "\\e[97;33u"),
        (D, txt("a"), HY | SU, P, "\\e[97;25u"),
        (D, txt("a"), S | AL | C | SU, P, "\\e[97;16u"),
        (D, txt("a"), CAPS, P, "a"),
        (D, txt("a"), NUM, P, "a"),
        (D, txt("a"), C | CAPS, P, "\\e[97;69u"),
        (D, txt("a"), C | NUM, P, "\\e[97;133u"),
        (D, txt("a"), C | CAPS | NUM, P, "\\e[97;197u"),
        (D, txt("é"), C, P, "\\e[233;5u"),
        (D, txt("😀"), C, P, "\\e[128512;5u"),
        (D, txt("1"), C, P, "\\e[49;5u"),
        (D, txt("["), C, P, "\\e[91;5u"),
        (D, txt("i"), C, P, "\\e[105;5u"),
        (D, txt("m"), C, P, "\\e[109;5u"),
        (D, txt(" "), C, P, "\\e[32;5u"),
        (D, txt(" "), NO, P, " "),
        (D, txt("ab"), NO, P, "ab"),
        (D, txt("ab"), NO, Rel, "<rien>"),
    ]);
}

#[test]
fn disambiguate_functional_keys() {
    check(&[
        (D, nm(Named::Escape), NO, P, "\\e[27u"),
        (D, nm(Named::Escape), S, P, "\\e[27;2u"),
        (D, nm(Named::Escape), C, P, "\\e[27;5u"),
        (D, nm(Named::Enter), NO, P, "\r"),
        (D, nm(Named::Tab), NO, P, "\t"),
        (D, nm(Named::Backspace), NO, P, "\x7f"),
        (D, nm(Named::Enter), C, P, "\\e[13;5u"),
        (D, nm(Named::Enter), S, P, "\\e[13;2u"),
        (D, nm(Named::Tab), S, P, "\\e[9;2u"),
        (D, nm(Named::Backspace), C, P, "\\e[127;5u"),
        (D, nm(Named::Backspace), AL, P, "\\e[127;3u"),
        (D, nm(Named::Enter), CAPS, P, "\r"),
        (D, nm(Named::Up), NO, P, "\\e[A"),
        (D, nm(Named::Down), NO, P, "\\e[B"),
        (D, nm(Named::Right), NO, P, "\\e[C"),
        (D, nm(Named::Left), NO, P, "\\e[D"),
        (D, nm(Named::Up), C, P, "\\e[1;5A"),
        (D, nm(Named::Up), S, P, "\\e[1;2A"),
        (D, nm(Named::Up), NUM, P, "\\e[1;129A"),
        (D, nm(Named::Up), S | CAPS, P, "\\e[1;66A"),
        (D, nm(Named::Home), NO, P, "\\e[H"),
        (D, nm(Named::End), AL, P, "\\e[1;3F"),
        (D, nm(Named::Insert), NO, P, "\\e[2~"),
        (D, nm(Named::Delete), NO, P, "\\e[3~"),
        (D, nm(Named::Delete), C, P, "\\e[3;5~"),
        (D, nm(Named::PageUp), NO, P, "\\e[5~"),
        (D, nm(Named::PageDown), S, P, "\\e[6;2~"),
        (D, nm(Named::F(1)), NO, P, "\\e[P"),
        (D, nm(Named::F(1)), S, P, "\\e[1;2P"),
        (D, nm(Named::F(2)), NO, P, "\\e[Q"),
        (D, nm(Named::F(3)), NO, P, "\\e[13~"),
        (D, nm(Named::F(3)), C, P, "\\e[13;5~"),
        (D, nm(Named::F(4)), NO, P, "\\e[S"),
        (D, nm(Named::F(5)), NO, P, "\\e[15~"),
        (D, nm(Named::F(6)), NO, P, "\\e[17~"),
        (D, nm(Named::F(7)), NO, P, "\\e[18~"),
        (D, nm(Named::F(8)), NO, P, "\\e[19~"),
        (D, nm(Named::F(9)), NO, P, "\\e[20~"),
        (D, nm(Named::F(10)), NO, P, "\\e[21~"),
        (D, nm(Named::F(11)), NO, P, "\\e[23~"),
        (D, nm(Named::F(12)), NO, P, "\\e[24~"),
        (D, nm(Named::F(12)), AL, P, "\\e[24;3~"),
        (D, nm(Named::F(13)), NO, P, "\\e[57376u"),
        (D, nm(Named::F(14)), NO, P, "\\e[57377u"),
        (D, nm(Named::F(20)), NO, P, "\\e[57383u"),
        (D, nm(Named::F(24)), NO, P, "\\e[57387u"),
        (D, nm(Named::F(25)), NO, P, "\\e[57388u"),
        (D, nm(Named::F(26)), NO, P, "\\e[57389u"),
        (D, nm(Named::F(30)), NO, P, "\\e[57393u"),
        (D, nm(Named::F(35)), NO, P, "\\e[57398u"),
        (D, nm(Named::F(35)), C, P, "\\e[57398;5u"),
        (D, nm(Named::F(36)), NO, P, "<rien>"),
        (D, nm(Named::F(0)), NO, P, "<rien>"),
        (D, nm(Named::Menu), NO, P, "\\e[57363u"),
        (D, nm(Named::PrintScreen), NO, P, "\\e[57361u"),
        (D, nm(Named::Pause), NO, P, "\\e[57362u"),
        (D, nm(Named::ScrollLock), NO, P, "\\e[57359u"),
    ]);
}

#[test]
fn keypad_media_and_modifier_keys() {
    use Media::*;
    let media = [
        Play,
        Pause,
        PlayPause,
        Reverse,
        Stop,
        FastForward,
        Rewind,
        TrackNext,
        TrackPrevious,
        Record,
        VolumeDown,
        VolumeUp,
        Mute,
    ];
    for (i, m) in media.into_iter().enumerate() {
        let want = format!("\\e[{}u", 57428 + i);
        assert_eq!(run(D, nm(Named::Media(m)), NO, P), want, "{m:?}");
    }
    check(&[
        (D, kp(Keypad::Digit(0)), NO, P, "0"),
        (D, kp(Keypad::Digit(5)), NO, P, "5"),
        (D, kp(Keypad::Add), NO, P, "+"),
        (D, kp(Keypad::Enter), NO, P, "\r"),
        (D, kp(Keypad::Digit(1)), C, P, "\\e[57400;5u"),
        (D, kp(Keypad::Left), NO, P, "\\e[57417u"),
        (D, kp(Keypad::Begin), NO, P, "\\e[57427u"),
        (D | R, kp(Keypad::Digit(0)), NO, P, "\\e[57399u"),
        (D | R, kp(Keypad::Digit(9)), NO, P, "\\e[57408u"),
        (D | R, kp(Keypad::Decimal), NO, P, "\\e[57409u"),
        (D | R, kp(Keypad::Divide), NO, P, "\\e[57410u"),
        (D | R, kp(Keypad::Multiply), NO, P, "\\e[57411u"),
        (D | R, kp(Keypad::Subtract), NO, P, "\\e[57412u"),
        (D | R, kp(Keypad::Add), NO, P, "\\e[57413u"),
        (D | R, kp(Keypad::Enter), NO, P, "\\e[57414u"),
        (D | R, kp(Keypad::Equal), NO, P, "\\e[57415u"),
        (D | R, kp(Keypad::Separator), NO, P, "\\e[57416u"),
        (D | R, kp(Keypad::Right), NO, P, "\\e[57418u"),
        (D | R, kp(Keypad::Up), NO, P, "\\e[57419u"),
        (D | R, kp(Keypad::Down), NO, P, "\\e[57420u"),
        (D | R, kp(Keypad::PageUp), NO, P, "\\e[57421u"),
        (D | R, kp(Keypad::PageDown), NO, P, "\\e[57422u"),
        (D | R, kp(Keypad::Home), NO, P, "\\e[57423u"),
        (D | R, kp(Keypad::End), NO, P, "\\e[57424u"),
        (D | R, kp(Keypad::Insert), NO, P, "\\e[57425u"),
        (D | R, kp(Keypad::Delete), NO, P, "\\e[57426u"),
        // Locks and lone modifiers: only with "report all".
        (D, nm(Named::CapsLock), NO, P, "<rien>"),
        (D, nm(Named::NumLock), NO, P, "<rien>"),
        (D, nm(Named::Modifier(ModKey::LeftShift)), NO, P, "<rien>"),
        (R, nm(Named::CapsLock), CAPS, P, "\\e[57358;65u"),
        (R, nm(Named::NumLock), NUM, P, "\\e[57360;129u"),
        (
            R,
            nm(Named::Modifier(ModKey::LeftShift)),
            NO,
            P,
            "\\e[57441;2u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::LeftControl)),
            NO,
            P,
            "\\e[57442;5u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::LeftAlt)),
            NO,
            P,
            "\\e[57443;3u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::LeftSuper)),
            NO,
            P,
            "\\e[57444;9u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::LeftHyper)),
            NO,
            P,
            "\\e[57445;17u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::LeftMeta)),
            NO,
            P,
            "\\e[57446;33u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::RightShift)),
            NO,
            P,
            "\\e[57447;2u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::RightControl)),
            NO,
            P,
            "\\e[57448;5u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::RightAlt)),
            NO,
            P,
            "\\e[57449;3u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::RightSuper)),
            NO,
            P,
            "\\e[57450;9u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::RightHyper)),
            NO,
            P,
            "\\e[57451;17u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::RightMeta)),
            NO,
            P,
            "\\e[57452;33u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::IsoLevel3Shift)),
            NO,
            P,
            "\\e[57453u",
        ),
        (
            R,
            nm(Named::Modifier(ModKey::IsoLevel5Shift)),
            NO,
            P,
            "\\e[57454u",
        ),
        (
            R | E,
            nm(Named::Modifier(ModKey::LeftShift)),
            S,
            Rel,
            "\\e[57441;1:3u",
        ),
        (
            R | E,
            nm(Named::Modifier(ModKey::LeftControl)),
            C | S,
            Rel,
            "\\e[57442;2:3u",
        ),
        (
            R | E,
            nm(Named::Modifier(ModKey::LeftShift)),
            NO,
            Rep,
            "\\e[57441;2:2u",
        ),
    ]);
}

#[test]
fn event_types() {
    check(&[
        (D | E, txt("a"), NO, P, "a"),
        (D | E, txt("a"), NO, Rep, "a"),
        (D | E, txt("a"), NO, Rel, "\\e[97;1:3u"),
        (D | E, txt("a"), C, P, "\\e[97;5u"),
        (D | E, txt("a"), C, Rep, "\\e[97;5:2u"),
        (D | E, txt("a"), C, Rel, "\\e[97;5:3u"),
        (D, txt("a"), C, Rel, "<rien>"),
        (D, txt("a"), C, Rep, "\\e[97;5u"),
        (D, nm(Named::Up), NO, Rep, "\\e[A"),
        (D | E, nm(Named::Enter), NO, Rel, "<rien>"),
        (D | E, nm(Named::Tab), NO, Rel, "<rien>"),
        (D | E, nm(Named::Backspace), NO, Rel, "<rien>"),
        (D | E, nm(Named::Enter), NO, Rep, "\r"),
        (R | E, nm(Named::Enter), NO, Rel, "\\e[13;1:3u"),
        (R | E, nm(Named::Tab), NO, Rel, "\\e[9;1:3u"),
        (R | E, nm(Named::Backspace), NO, Rel, "\\e[127;1:3u"),
        (R, nm(Named::Enter), NO, P, "\\e[13u"),
        (D | E, nm(Named::Escape), NO, Rel, "\\e[27;1:3u"),
        (D | E, nm(Named::Escape), NO, P, "\\e[27u"),
        (D | E, nm(Named::Up), NO, P, "\\e[A"),
        (D | E, nm(Named::Up), NO, Rep, "\\e[1;1:2A"),
        (D | E, nm(Named::Up), NO, Rel, "\\e[1;1:3A"),
        (D | E, nm(Named::Up), C, Rep, "\\e[1;5:2A"),
        (D | E, nm(Named::Down), S, Rel, "\\e[1;2:3B"),
        (D | E, nm(Named::Delete), NO, Rel, "\\e[3;1:3~"),
        (D | E, nm(Named::F(5)), S, Rel, "\\e[15;2:3~"),
        (D | E, nm(Named::F(1)), NO, Rel, "\\e[1;1:3P"),
        (D | E, nm(Named::F(3)), NO, Rep, "\\e[13;1:2~"),
        (D | E, nm(Named::F(13)), NO, Rel, "\\e[57376;1:3u"),
        (D | E, nm(Named::Home), AL, Rep, "\\e[1;3:2H"),
        (R | E, txt("a"), NO, P, "\\e[97u"),
        (R | E, txt("a"), NO, Rep, "\\e[97;1:2u"),
        (R | E, txt("a"), NO, Rel, "\\e[97;1:3u"),
        (R | E, txt("a"), S, Rel, "\\e[97;2:3u"),
    ]);
}

#[test]
fn report_all_keys_and_text() {
    check(&[
        (R, txt("a"), NO, P, "\\e[97u"),
        (R, txt("A"), S, P, "\\e[97;2u"),
        (R, txt(" "), NO, P, "\\e[32u"),
        (R, txt("1"), NO, P, "\\e[49u"),
        (R, nm(Named::Enter), NO, P, "\\e[13u"),
        (R, nm(Named::Tab), NO, P, "\\e[9u"),
        (R, nm(Named::Backspace), NO, P, "\\e[127u"),
        (R, nm(Named::Escape), NO, P, "\\e[27u"),
        (R, nm(Named::Up), NO, P, "\\e[A"),
        (R | T, txt("a"), NO, P, "\\e[97;;97u"),
        (R | T, txt("A"), S, P, "\\e[97;2;65u"),
        (R | T, txt("a"), C, P, "\\e[97;5u"),
        (R | T, txt("a"), AL, P, "\\e[97;3u"),
        (R | T, txt("a"), SU, P, "\\e[97;9u"),
        (R | T, txt("a"), CAPS, P, "\\e[97;65;97u"),
        (R | T, txt("A"), CAPS, P, "\\e[97;65;65u"),
        (R | T, txt("é"), NO, P, "\\e[233;;233u"),
        (R | T, txt("a"), NO, Rel, "<rien>"),
        (R | T | E, txt("a"), NO, P, "\\e[97;;97u"),
        (R | T | E, txt("a"), NO, Rep, "\\e[97;1:2;97u"),
        (R | T | E, txt("a"), NO, Rel, "\\e[97;1:3u"),
        (R | T | E, txt("A"), S, Rep, "\\e[97;2:2;65u"),
        (D | T, txt("a"), NO, P, "a"),
        (R | T, nm(Named::Enter), NO, P, "\\e[13u"),
        (R | T, nm(Named::Escape), NO, P, "\\e[27u"),
        (R | T, nm(Named::Up), NO, P, "\\e[A"),
        (R | T, nm(Named::F(1)), S, P, "\\e[1;2P"),
    ]);
    let ev = |k, m: u8, t: &str| KeyEvent::new(k, Mods(m)).with_text(t);
    let got = |e: KeyEvent| show(encode_key_event(&e, kmode(R | T)));
    assert_eq!(got(ev(txt("a"), NO, "b")), "\\e[97;;98u");
    assert_eq!(got(ev(kp(Keypad::Digit(1)), NO, "1")), "\\e[57400;;49u");
    assert_eq!(got(ev(nm(Named::Enter), NO, "\r")), "\\e[13u");
    assert_eq!(got(ev(txt("a"), NO, "ab")), "\\e[97;;97:98u");
    assert_eq!(got(ev(nm(Named::Tab), NO, "\t")), "\\e[9u");
}

#[test]
fn alternate_keys() {
    let alt = |flags, k: Key, m: u8, uns: char, base: Option<char>| {
        let mut e = KeyEvent::new(k, Mods(m)).with_unshifted(uns);
        if let Some(b) = base {
            e = e.with_base_layout(b);
        }
        show(encode_key_event(&e, kmode(flags)))
    };
    // Example from the specification: Shift + "a" with "alternate keys".
    assert_eq!(alt(R | A, txt("A"), S, 'a', None), "\\e[97:65;2u");
    assert_eq!(alt(D | A, txt("A"), S, 'a', None), "A");
    assert_eq!(alt(D | A, txt("A"), S | C, 'a', None), "\\e[97:65;6u");
    assert_eq!(alt(D | A, txt("a"), C, 'a', None), "\\e[97;5u");
    assert_eq!(alt(D | A, txt("с"), C, 'с', Some('c')), "\\e[1089::99;5u");
    assert_eq!(
        alt(D | A, txt("С"), S | C, 'с', Some('c')),
        "\\e[1089:1057:99;6u"
    );
    assert_eq!(alt(R | A, txt("!"), S, '1', None), "\\e[49:33;2u");
    assert_eq!(alt(R | A, txt("!"), S, '1', Some('1')), "\\e[49:33;2u");
    assert_eq!(alt(R | A, txt("a"), NO, 'a', Some('a')), "\\e[97u");
    assert_eq!(alt(R | A, txt("ф"), NO, 'ф', Some('a')), "\\e[1092::97u");
    assert_eq!(
        alt(R | A | T, txt("Ф"), S, 'ф', Some('a')),
        "\\e[1092:1060:97;2;1060u"
    );
    // Without the flag, no alternate key.
    assert_eq!(alt(D, txt("с"), C, 'с', Some('c')), "\\e[1089;5u");
    assert_eq!(alt(R, txt("A"), S, 'a', None), "\\e[97;2u");
    // Named keys have no alternates.
    assert_eq!(alt(D | A, nm(Named::Up), C, 'x', Some('y')), "\\e[1;5A");
}

#[test]
fn legacy_when_no_flag() {
    // No flag: fall back to legacy mode.
    assert_eq!(show(encode_key(&txt("a"), Mods(C), kmode(0))), "\u{1}");
    assert_eq!(
        show(encode_key(&nm(Named::Escape), Mods(0), kmode(0))),
        "\\e"
    );
}

#[test]
fn keyboard_modes_bits_map_to_term_mode() {
    assert_eq!(kmode(0), TermMode::empty());
    assert_eq!(kmode(31), TermMode::KITTY_KEYBOARD_PROTOCOL);
    assert_eq!(kmode(D), TermMode::DISAMBIGUATE_ESC_CODES);
    assert_eq!(kmode(E), TermMode::REPORT_EVENT_TYPES);
    assert_eq!(kmode(A), TermMode::REPORT_ALTERNATE_KEYS);
    assert_eq!(kmode(R), TermMode::REPORT_ALL_KEYS_AS_ESC);
    assert_eq!(kmode(T), TermMode::REPORT_ASSOCIATED_TEXT);
}
