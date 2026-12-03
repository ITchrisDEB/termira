//! DECCIR (cursor information report) and the keyboard side of vttest menu 5:
//! DECARM, DECBKM, DECNKM, VT52 keys, Return under LNM.
//! References: xterm ctlseqs (DECRQPSR names DECCIR, DECARM/DECBKM/DECNKM, VT52 mode), VT420 programming
//! manual (DECCIR layout: Pr;Pc;Pp;Srend;Satt;Sflag;Pgl;Pgr;Scss;Sdesig, each S field = 0x40 + bits).
//! The DECCIR field layout is from the VT420 manual, not re-read here (the xterm page only says "refer to it").

use termira_conformance::T;
use termira_term::input::{encode_key_event, Key, KeyAction, KeyEvent, Keypad, Mods, Named};

fn keys(t: &T, key: Key, mods: u8, action: KeyAction) -> Option<String> {
    let ev = KeyEvent::new(key, Mods(mods)).with_action(action);
    encode_key_event(&ev, t.mode()).map(|v| String::from_utf8(v).unwrap())
}
fn press(t: &T, n: Named) -> Option<String> {
    keys(t, Key::Named(n), 0, KeyAction::Press)
}

#[test]
fn deccir_default_state() {
    let mut t = T::new(20, 5);
    t.feed("\x1b[1$w");
    assert_eq!(t.reply(), "\x1bP1$u1;1;1;@;@;@;0;2;@;BBBB\x1b\\");
}

#[test]
fn deccir_position_and_rendition() {
    let mut t = T::new(20, 5);
    t.feed("\x1b[3;7H\x1b[1;4;7m\x1b[1\"q\x1b[1$w");
    assert_eq!(t.reply(), "\x1bP1$u3;7;1;K;A;@;0;2;@;BBBB\x1b\\");
}

#[test]
fn deccir_origin_mode_is_relative_and_flagged() {
    let mut t = T::new(20, 10);
    t.feed("\x1b[3;6r\x1b[?6h\x1b[2;4H\x1b[1$w");
    assert_eq!(t.reply(), "\x1bP1$u2;4;1;@;@;A;0;2;@;BBBB\x1b\\");
}

#[test]
fn deccir_wrap_pending_and_charsets() {
    let mut t = T::new(5, 3);
    t.feed("\x1b(0\x1b)A\x1b[1;1Habcde\x0e\x1b[1$w");
    // After five characters the cursor is on column 5 with the wrap pending (bit 8); G1 is active (Pgl 1).
    assert_eq!(t.reply(), "\x1bP1$u1;5;1;@;@;H;1;2;@;0ABB\x1b\\");
}

#[test]
fn deccir_single_shift_flag() {
    let mut t = T::new(10, 3);
    t.feed("\x1bN\x1b[1$w");
    assert_eq!(t.reply(), "\x1bP1$u1;1;1;@;@;B;0;2;@;BBBB\x1b\\");
    t.feed("\x1bO\x1b[1$w");
    assert_eq!(t.reply(), "\x1bP1$u1;1;1;@;@;D;0;2;@;BBBB\x1b\\");
}

#[test]
fn decarm_stops_repeat_events_only() {
    let mut t = T::new(10, 3);
    assert_eq!(keys(&t, Key::Text("a".into()), 0, KeyAction::Repeat).as_deref(), Some("a"));
    t.feed("\x1b[?8l");
    assert_eq!(keys(&t, Key::Text("a".into()), 0, KeyAction::Repeat), None);
    assert_eq!(keys(&t, Key::Text("a".into()), 0, KeyAction::Press).as_deref(), Some("a"));
    t.feed("\x1b[?8$p");
    assert_eq!(t.reply(), "\x1b[?8;2$y");
    t.feed("\x1b[?8h");
    assert_eq!(keys(&t, Key::Text("a".into()), 0, KeyAction::Repeat).as_deref(), Some("a"));
}

#[test]
fn decbkm_selects_bs_or_del() {
    let mut t = T::new(10, 3);
    assert_eq!(press(&t, Named::Backspace).as_deref(), Some("\x7f"));
    t.feed("\x1b[?67h");
    assert_eq!(press(&t, Named::Backspace).as_deref(), Some("\x08"));
    assert_eq!(keys(&t, Key::Named(Named::Backspace), Mods::CTRL, KeyAction::Press).as_deref(), Some("\x7f"));
    t.feed("\x1b[?67$p");
    assert_eq!(t.reply(), "\x1b[?67;1$y");
    t.feed("\x1b[?67l");
    assert_eq!(press(&t, Named::Backspace).as_deref(), Some("\x7f"));
}

#[test]
fn decnkm_is_the_same_state_as_deckpam() {
    let mut t = T::new(10, 3);
    let k = Named::Keypad(Keypad::Digit(5));
    assert_eq!(press(&t, k).as_deref(), Some("5"));
    t.feed("\x1b[?66h");
    assert_eq!(press(&t, k).as_deref(), Some("\x1bOu"));
    t.feed("\x1b>");
    assert_eq!(press(&t, k).as_deref(), Some("5"));
    t.feed("\x1b=");
    assert_eq!(press(&t, k).as_deref(), Some("\x1bOu"));
    t.feed("\x1b[?66l");
    assert_eq!(press(&t, k).as_deref(), Some("5"));
}

#[test]
fn cursor_keys_follow_deckcm() {
    let mut t = T::new(10, 3);
    assert_eq!(press(&t, Named::Up).as_deref(), Some("\x1b[A"));
    t.feed("\x1b[?1h");
    assert_eq!(press(&t, Named::Up).as_deref(), Some("\x1bOA"));
    assert_eq!(press(&t, Named::F(1)).as_deref(), Some("\x1bOP"));
}

#[test]
fn vt52_keys() {
    let mut t = T::new(10, 3);
    t.feed("\x1b[?2l");
    assert_eq!(press(&t, Named::Up).as_deref(), Some("\x1bA"));
    assert_eq!(press(&t, Named::Down).as_deref(), Some("\x1bB"));
    assert_eq!(press(&t, Named::Right).as_deref(), Some("\x1bC"));
    assert_eq!(press(&t, Named::Left).as_deref(), Some("\x1bD"));
    assert_eq!(press(&t, Named::F(2)).as_deref(), Some("\x1bQ"));
    let k5 = Named::Keypad(Keypad::Digit(5));
    assert_eq!(press(&t, k5).as_deref(), Some("5"));
    t.feed("\x1b=");
    assert_eq!(press(&t, k5).as_deref(), Some("\x1b?u"));
    t.feed("\x1b<");
    assert_eq!(press(&t, Named::Up).as_deref(), Some("\x1b[A"));
}

#[test]
fn return_follows_lnm() {
    let mut t = T::new(10, 3);
    assert_eq!(press(&t, Named::Enter).as_deref(), Some("\r"));
    t.feed("\x1b[20h");
    assert_eq!(press(&t, Named::Enter).as_deref(), Some("\r\n"));
    t.feed("\x1b[20l");
    assert_eq!(press(&t, Named::Enter).as_deref(), Some("\r"));
}
