//! xterm legacy mode, numeric keypad, and modifyOtherKeys.

use super::tests_kitty::{AL, C, NO, S, SU, kp, nm, show, txt};
use super::*;

const NONE: TermMode = TermMode::NONE;
const APP: TermMode = TermMode::APP_CURSOR;
const KEYPAD: TermMode = TermMode::APP_KEYPAD;
const MOK1: TermMode = TermMode::MODIFY_OTHER_KEYS_1;
const MOK2: TermMode = TermMode::MODIFY_OTHER_KEYS_2;

fn check(cases: &[(TermMode, Key, u8, &str)]) {
    let mut bad = Vec::new();
    for (i, (mode, key, mods, want)) in cases.iter().enumerate() {
        let got = show(encode_key(key, Mods(*mods), *mode));
        if got != *want {
            bad.push(format!(
                "case {i} ({key:?} mods {mods:#x}): expected {want}, got {got}"
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn text_and_control() {
    check(&[
        (NONE, txt("a"), NO, "a"),
        (NONE, txt("é"), NO, "é"),
        (NONE, txt("c"), C, "\u{3}"),
        (NONE, txt("x"), AL, "\\ex"),
        (NONE, txt(" "), C, "\u{0}"),
        (NONE, txt("a"), C | AL, "\\e\u{1}"),
        (NONE, txt("A"), C | S, "\u{1}"),
        (NONE, txt("z"), C, "\u{1a}"),
        (NONE, txt("["), C, "\\e"),
        (NONE, txt("\\"), C, "\u{1c}"),
        (NONE, txt("]"), C, "\u{1d}"),
        (NONE, txt("^"), C, "\u{1e}"),
        (NONE, txt("_"), C, "\u{1f}"),
        (NONE, txt("?"), C, "\x7f"),
        (NONE, txt("@"), C, "\u{0}"),
        (NONE, txt("2"), C, "\u{0}"),
        (NONE, txt("é"), C, "é"),
        (NONE, txt("é"), AL, "\\eé"),
        (NONE, txt("ab"), NO, "ab"),
        (NONE, txt("a"), SU, "a"),
        (NONE, txt(""), NO, "<rien>"),
    ]);
}

#[test]
fn cursor_and_editing_keys() {
    check(&[
        (NONE, nm(Named::Up), NO, "\\e[A"),
        (APP, nm(Named::Up), NO, "\\eOA"),
        (NONE, nm(Named::Down), NO, "\\e[B"),
        (NONE, nm(Named::Right), NO, "\\e[C"),
        (NONE, nm(Named::Left), NO, "\\e[D"),
        (APP, nm(Named::Left), C, "\\e[1;5D"),
        (NONE, nm(Named::Right), S | AL, "\\e[1;4C"),
        (NONE, nm(Named::Home), NO, "\\e[H"),
        (APP, nm(Named::Home), NO, "\\eOH"),
        (NONE, nm(Named::End), NO, "\\e[F"),
        (APP, nm(Named::End), NO, "\\eOF"),
        (NONE, nm(Named::Home), C, "\\e[1;5H"),
        (NONE, nm(Named::Up), SU, "\\e[1;9A"),
        (NONE, nm(Named::Up), C | S | AL | SU, "\\e[1;16A"),
        (NONE, nm(Named::Insert), NO, "\\e[2~"),
        (NONE, nm(Named::Delete), NO, "\\e[3~"),
        (NONE, nm(Named::PageUp), NO, "\\e[5~"),
        (NONE, nm(Named::PageUp), C, "\\e[5;5~"),
        (NONE, nm(Named::PageDown), NO, "\\e[6~"),
        (NONE, nm(Named::Delete), S, "\\e[3;2~"),
        (NONE, nm(Named::Menu), NO, "\\e[29~"),
        (NONE, nm(Named::Enter), NO, "\r"),
        (NONE, nm(Named::Enter), AL, "\\e\r"),
        (NONE, nm(Named::Tab), NO, "\t"),
        (NONE, nm(Named::Tab), S, "\\e[Z"),
        (NONE, nm(Named::Tab), AL, "\\e\t"),
        (NONE, nm(Named::Backspace), NO, "\x7f"),
        (NONE, nm(Named::Backspace), C, "\u{8}"),
        (NONE, nm(Named::Backspace), AL, "\\e\x7f"),
        (NONE, nm(Named::Escape), NO, "\\e"),
        (NONE, nm(Named::Escape), AL, "\\e\\e"),
        (NONE, nm(Named::PrintScreen), NO, "<rien>"),
        (NONE, nm(Named::Pause), NO, "<rien>"),
        (NONE, nm(Named::CapsLock), NO, "<rien>"),
        (NONE, nm(Named::Media(Media::Mute)), NO, "<rien>"),
        (NONE, nm(Named::Modifier(ModKey::LeftShift)), NO, "<rien>"),
    ]);
}

#[test]
fn function_keys() {
    check(&[
        (NONE, nm(Named::F(1)), NO, "\\eOP"),
        (NONE, nm(Named::F(2)), NO, "\\eOQ"),
        (NONE, nm(Named::F(3)), NO, "\\eOR"),
        (NONE, nm(Named::F(4)), NO, "\\eOS"),
        (NONE, nm(Named::F(1)), S, "\\e[1;2P"),
        (NONE, nm(Named::F(2)), C, "\\e[1;5Q"),
        (NONE, nm(Named::F(3)), S, "\\e[13;2~"),
        (NONE, nm(Named::F(4)), AL, "\\e[1;3S"),
        (NONE, nm(Named::F(5)), NO, "\\e[15~"),
        (NONE, nm(Named::F(6)), NO, "\\e[17~"),
        (NONE, nm(Named::F(7)), NO, "\\e[18~"),
        (NONE, nm(Named::F(8)), NO, "\\e[19~"),
        (NONE, nm(Named::F(9)), NO, "\\e[20~"),
        (NONE, nm(Named::F(10)), NO, "\\e[21~"),
        (NONE, nm(Named::F(11)), NO, "\\e[23~"),
        (NONE, nm(Named::F(12)), NO, "\\e[24~"),
        (NONE, nm(Named::F(13)), NO, "\\e[25~"),
        (NONE, nm(Named::F(14)), NO, "\\e[26~"),
        (NONE, nm(Named::F(15)), NO, "\\e[28~"),
        (NONE, nm(Named::F(16)), NO, "\\e[29~"),
        (NONE, nm(Named::F(17)), NO, "\\e[31~"),
        (NONE, nm(Named::F(18)), NO, "\\e[32~"),
        (NONE, nm(Named::F(19)), NO, "\\e[33~"),
        (NONE, nm(Named::F(20)), NO, "\\e[34~"),
        (NONE, nm(Named::F(21)), NO, "\\e[42~"),
        (NONE, nm(Named::F(24)), NO, "\\e[45~"),
        (NONE, nm(Named::F(25)), NO, "\\e[46~"),
        (NONE, nm(Named::F(5)), C, "\\e[15;5~"),
        (NONE, nm(Named::F(12)), S | C, "\\e[24;6~"),
        (NONE, nm(Named::F(26)), NO, "<rien>"),
        (NONE, nm(Named::F(35)), NO, "<rien>"),
        (NONE, nm(Named::F(0)), NO, "<rien>"),
        (APP, nm(Named::F(1)), NO, "\\eOP"),
    ]);
}

#[test]
fn keypad() {
    check(&[
        (NONE, kp(Keypad::Digit(7)), NO, "7"),
        (NONE, kp(Keypad::Digit(0)), NO, "0"),
        (NONE, kp(Keypad::Enter), NO, "\r"),
        (NONE, kp(Keypad::Add), NO, "+"),
        (NONE, kp(Keypad::Subtract), NO, "-"),
        (NONE, kp(Keypad::Multiply), NO, "*"),
        (NONE, kp(Keypad::Divide), NO, "/"),
        (NONE, kp(Keypad::Decimal), NO, "."),
        (NONE, kp(Keypad::Equal), NO, "="),
        (NONE, kp(Keypad::Separator), NO, ","),
        (NONE, kp(Keypad::Digit(1)), AL, "\\e1"),
        (KEYPAD, kp(Keypad::Digit(0)), NO, "\\eOp"),
        (KEYPAD, kp(Keypad::Digit(1)), NO, "\\eOq"),
        (KEYPAD, kp(Keypad::Digit(7)), NO, "\\eOw"),
        (KEYPAD, kp(Keypad::Digit(9)), NO, "\\eOy"),
        (KEYPAD, kp(Keypad::Enter), NO, "\\eOM"),
        (KEYPAD, kp(Keypad::Add), NO, "\\eOk"),
        (KEYPAD, kp(Keypad::Subtract), NO, "\\eOm"),
        (KEYPAD, kp(Keypad::Multiply), NO, "\\eOj"),
        (KEYPAD, kp(Keypad::Divide), NO, "\\eOo"),
        (KEYPAD, kp(Keypad::Decimal), NO, "\\eOn"),
        (KEYPAD, kp(Keypad::Equal), NO, "\\eOX"),
        (KEYPAD, kp(Keypad::Digit(5)), C, "\\eO5u"),
        (KEYPAD, kp(Keypad::Enter), S, "\\eO2M"),
        (NONE, kp(Keypad::Digit(10)), NO, "<rien>"),
        (NONE, kp(Keypad::Left), NO, "\\e[D"),
        (APP, kp(Keypad::Up), NO, "\\eOA"),
        (NONE, kp(Keypad::Home), C, "\\e[1;5H"),
        (NONE, kp(Keypad::Delete), NO, "\\e[3~"),
        (NONE, kp(Keypad::PageDown), NO, "\\e[6~"),
        (NONE, kp(Keypad::Insert), NO, "\\e[2~"),
        (NONE, kp(Keypad::Begin), NO, "\\e[E"),
    ]);
}

#[test]
fn modify_other_keys_levels() {
    check(&[
        // Level 0: nothing special.
        (NONE, txt("1"), C, "1"),
        (NONE, txt("a"), AL, "\\ea"),
        // Level 2: every character with a modifier.
        (MOK2, txt("a"), NO, "a"),
        (MOK2, txt("a"), C, "\\e[27;5;97~"),
        (MOK2, txt("A"), S, "\\e[27;2;65~"),
        (MOK2, txt("a"), AL, "\\e[27;3;97~"),
        (MOK2, txt("!"), S, "!"),
        (MOK2, txt(" "), S, "\\e[27;2;32~"),
        (MOK2, txt("x"), SU, "\\e[27;9;120~"),
        (MOK2, txt("i"), C, "\\e[27;5;105~"),
        (MOK2, txt("1"), C, "\\e[27;5;49~"),
        (MOK2, txt("é"), C | AL, "\\e[27;7;233~"),
        (MOK2, nm(Named::Enter), NO, "\r"),
        (MOK2, nm(Named::Enter), C, "\\e[27;5;13~"),
        (MOK2, nm(Named::Enter), S, "\\e[27;2;13~"),
        (MOK2, nm(Named::Enter), AL, "\\e[27;3;13~"),
        (MOK2, nm(Named::Tab), C, "\\e[27;5;9~"),
        (MOK2, nm(Named::Tab), S, "\\e[27;2;9~"),
        (MOK2, nm(Named::Tab), NO, "\t"),
        (MOK2, nm(Named::Backspace), C, "\\e[27;5;127~"),
        (MOK2, nm(Named::Backspace), NO, "\x7f"),
        (MOK2, nm(Named::Escape), S, "\\e[27;2;27~"),
        (MOK2, nm(Named::Escape), NO, "\\e"),
        (MOK2, nm(Named::Up), C, "\\e[1;5A"),
        // Level 1: only what legacy mode cannot express.
        (MOK1, txt("a"), C, "\u{1}"),
        (MOK1, txt("A"), C | S, "\\e[27;6;65~"),
        (MOK1, txt("1"), C, "\\e[27;5;49~"),
        (MOK1, txt(","), C, "\\e[27;5;44~"),
        (MOK1, txt("a"), AL, "\\ea"),
        (MOK1, txt("a"), SU, "\\e[27;9;97~"),
        (MOK1, txt("A"), S, "A"),
        (MOK1, nm(Named::Enter), C, "\\e[27;5;13~"),
        (MOK1, nm(Named::Enter), S, "\r"),
        (MOK1, nm(Named::Tab), S, "\\e[Z"),
        (MOK1, nm(Named::Tab), C, "\\e[27;5;9~"),
    ]);
    assert_eq!(modify_other_level(NONE), 0);
    assert_eq!(modify_other_level(MOK1), 1);
    assert_eq!(modify_other_level(MOK2), 2);
    assert_eq!(modify_other_level(MOK1 | MOK2), 2);
}

#[test]
fn release_gives_nothing_and_repeat_is_press() {
    let rel = KeyEvent::new(txt("a"), Mods(0)).with_action(KeyAction::Release);
    assert_eq!(encode_key_event(&rel, NONE), None);
    let rep = KeyEvent::new(nm(Named::Up), Mods(0)).with_action(KeyAction::Repeat);
    assert_eq!(encode_key_event(&rep, NONE).unwrap(), b"\x1b[A");
}

#[test]
fn alternate_scroll_arrows() {
    assert_eq!(alternate_scroll(true, 2, NONE), b"\x1b[A\x1b[A");
    assert_eq!(alternate_scroll(false, 1, APP), b"\x1bOB");
    assert_eq!(alternate_scroll(true, 1, APP), b"\x1bOA");
    assert_eq!(alternate_scroll(false, 3, NONE), b"\x1b[B\x1b[B\x1b[B");
    assert!(alternate_scroll(true, 0, NONE).is_empty());
}
