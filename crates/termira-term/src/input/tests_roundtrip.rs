//! Round trip: encoding, then decoding by a small test decoder (application side),
//! and integration with `Term` (mode stack `CSI > u`, `CSI < u`, `CSI = u`, `CSI ? u`).

use super::tests_kitty::{A, D, E, R, T, kmode};
use super::*;
use crate::event::{Event, EventListener};
use crate::grid::Dimensions;
use crate::term::{Config, Term};
use crate::vte::ansi::{Processor, StdSyncHandler};
use std::cell::RefCell;
use std::rc::Rc;

/// What a program that reads the Kitty protocol recovers from a sequence.
#[derive(Debug, Default, PartialEq, Eq)]
struct Decoded {
    code: u32,
    shifted: Option<u32>,
    base: Option<u32>,
    /// Modifier bits (parameter - 1).
    mods: u32,
    /// 1 press, 2 repeat, 3 release.
    event: u32,
    text: Vec<u32>,
    fin: char,
}

fn decode(bytes: &[u8]) -> Option<Decoded> {
    let s = std::str::from_utf8(bytes).ok()?.strip_prefix("\x1b[")?;
    let fin = s.chars().last()?;
    let body = &s[..s.len() - fin.len_utf8()];
    let mut fields = body.split(';');
    let num = |x: &str| -> Option<u32> { if x.is_empty() { None } else { x.parse().ok() } };
    let mut d = Decoded {
        event: 1,
        fin,
        ..Default::default()
    };
    let mut keyf = fields.next()?.split(':');
    d.code = num(keyf.next()?).unwrap_or(1);
    d.shifted = keyf.next().and_then(num);
    d.base = keyf.next().and_then(num);
    if let Some(mf) = fields.next() {
        let mut p = mf.split(':');
        d.mods = num(p.next()?).map_or(0, |v| v - 1);
        if let Some(e) = p.next() {
            d.event = num(e)?;
        }
    }
    if let Some(tf) = fields.next() {
        d.text = tf.split(':').filter_map(num).collect();
    }
    Some(d)
}

#[test]
fn decoder_reads_spec_examples() {
    // Examples from the protocol document.
    let d = decode(b"\x1b[97;5u").unwrap();
    assert_eq!((d.code, d.mods, d.event), (97, 4, 1));
    let d = decode(b"\x1b[97:65;2u").unwrap();
    assert_eq!((d.code, d.shifted, d.mods), (97, Some(65), 1));
    let d = decode(b"\x1b[1089::99;5u").unwrap();
    assert_eq!((d.code, d.shifted, d.base), (1089, None, Some(99)));
    let d = decode(b"\x1b[97;1:3u").unwrap();
    assert_eq!((d.mods, d.event), (0, 3));
    let d = decode(b"\x1b[97;;228u").unwrap();
    assert_eq!(d.text, vec![228]);
    let d = decode(b"\x1b[1;5:2A").unwrap();
    assert_eq!((d.code, d.fin, d.mods, d.event), (1, 'A', 4, 2));
    assert_eq!(decode(b"\x1b[27u").unwrap().code, 27);
    assert_eq!(decode(b"abc"), None);
}

fn keys() -> Vec<(Key, Option<char>, Option<char>)> {
    vec![
        (Key::Text("a".into()), None, None),
        (Key::Text("A".into()), Some('a'), None),
        (Key::Text("1".into()), None, None),
        (Key::Text("é".into()), None, None),
        (Key::Text("ф".into()), Some('ф'), Some('a')),
        (Key::Named(Named::Up), None, None),
        (Key::Named(Named::F(5)), None, None),
        (Key::Named(Named::F(13)), None, None),
        (Key::Named(Named::Enter), None, None),
        (Key::Named(Named::Escape), None, None),
        (Key::Named(Named::Delete), None, None),
        (Key::Named(Named::Keypad(Keypad::Digit(3))), None, None),
        (Key::Named(Named::Media(Media::Mute)), None, None),
    ]
}

#[test]
fn encode_then_decode_everything() {
    let flag_sets = [
        D,
        D | E,
        D | E | A,
        R,
        R | E,
        R | E | A | T,
        D | A | T,
        D | E | A | R | T,
    ];
    let actions = [KeyAction::Press, KeyAction::Repeat, KeyAction::Release];
    let mut n_seq = 0usize;
    for flags in flag_sets {
        let mode = kmode(flags);
        for (key, uns, base) in keys() {
            for mods in 0..=255u8 {
                for action in actions {
                    let mut ev = KeyEvent::new(key.clone(), Mods(mods)).with_action(action);
                    if let Some(u) = uns {
                        ev = ev.with_unshifted(u);
                    }
                    if let Some(b) = base {
                        ev = ev.with_base_layout(b);
                    }
                    let ctx = format!("{flags:#x} {key:?} {mods:#x} {action:?}");
                    let out = encode_key_event(&ev, mode);
                    let Some(out) = out else {
                        // Nothing: only a release without the flag, or a plain key.
                        assert!(action == KeyAction::Release || flags & R == 0, "{ctx}");
                        continue;
                    };
                    let Some(d) = decode(&out) else {
                        // Raw text or a legacy byte: never for a release, nor with "report all".
                        assert_ne!(action, KeyAction::Release, "{ctx}");
                        assert_eq!(flags & R, 0, "{ctx}");
                        assert_eq!(mods & 0x3f & !Mods::SHIFT, 0, "{ctx}");
                        continue;
                    };
                    n_seq += 1;
                    assert_eq!(
                        d.mods,
                        Mods(mods).kitty_param() as u32 - 1,
                        "modificateurs {ctx} : {out:?}"
                    );
                    let want_event = match action {
                        KeyAction::Press => 1,
                        KeyAction::Repeat if flags & E != 0 => 2,
                        KeyAction::Repeat => 1,
                        KeyAction::Release => 3,
                    };
                    assert_eq!(d.event, want_event, "event {ctx}");
                    match &key {
                        Key::Text(t) => {
                            let first = t.chars().next().unwrap();
                            let code = uns.unwrap_or_else(|| first.to_lowercase().next().unwrap());
                            assert_eq!(d.code, code as u32, "{ctx}");
                            assert_eq!(d.fin, 'u');
                            if flags & A != 0 {
                                let shifted = (mods & Mods::SHIFT != 0 && first as u32 != d.code)
                                    .then_some(first as u32);
                                assert_eq!(d.shifted, shifted, "{ctx}");
                                let b = base
                                    .map(|b| b as u32)
                                    .filter(|b| *b != d.code && Some(*b) != Some(first as u32));
                                assert_eq!(d.base, b, "{ctx}");
                            } else {
                                assert_eq!((d.shifted, d.base), (None, None), "{ctx}");
                            }
                            let blocks = mods
                                & (Mods::ALT | Mods::CTRL | Mods::SUPER | Mods::HYPER | Mods::META)
                                != 0;
                            if flags & T != 0 && action != KeyAction::Release && !blocks {
                                assert_eq!(d.text, vec![first as u32], "{ctx}");
                            } else {
                                assert!(d.text.is_empty(), "{ctx}");
                            }
                        }
                        Key::Named(n) => {
                            assert_eq!(Some((d.code, d.fin)), kitty::named_code(*n), "{ctx}");
                            assert_eq!(d.shifted, None, "{ctx}");
                        }
                    }
                }
            }
        }
    }
    assert!(n_seq > 20_000, "too few sequences: {n_seq}");
}

// ------------------------------------------------------------- Real Term

#[derive(Clone, Default)]
struct Sink(Rc<RefCell<Vec<String>>>);
impl EventListener for Sink {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(s) = event {
            self.0.borrow_mut().push(s);
        }
    }
}

struct Sz;
impl Dimensions for Sz {
    fn total_lines(&self) -> usize {
        10
    }
    fn screen_lines(&self) -> usize {
        10
    }
    fn columns(&self) -> usize {
        40
    }
}

struct Rig {
    term: Term<Sink>,
    proc: Processor<StdSyncHandler>,
    sink: Sink,
}

impl Rig {
    fn new() -> Rig {
        let sink = Sink::default();
        let config = Config {
            kitty_keyboard: true,
            ..Config::default()
        };
        Rig {
            term: Term::new(config, &Sz, sink.clone()),
            proc: Processor::new(),
            sink,
        }
    }
    fn feed(&mut self, s: &str) {
        self.proc.advance(&mut self.term, s.as_bytes());
    }
    fn kitty(&self) -> TermMode {
        *self.term.mode() & TermMode::KITTY_KEYBOARD_PROTOCOL
    }
    fn query(&mut self, q: &str) -> String {
        self.sink.0.borrow_mut().clear();
        self.feed(q);
        self.sink.0.borrow().join("")
    }
}

#[test]
fn term_keyboard_mode_stack() {
    let mut r = Rig::new();
    assert_eq!(r.query("\x1b[?u"), "\x1b[?0u");
    r.feed("\x1b[>5u");
    assert_eq!(r.kitty(), kmode(D | A));
    assert_eq!(r.query("\x1b[?u"), "\x1b[?5u");
    r.feed("\x1b[>8u");
    assert_eq!(r.kitty(), kmode(R));
    assert_eq!(r.query("\x1b[?u"), "\x1b[?8u");
    r.feed("\x1b[<u");
    assert_eq!(r.kitty(), kmode(D | A));
    // `CSI = flags ; 2 u`: union; `; 3`: difference; `; 1` (or nothing): replacement.
    r.feed("\x1b[=2;2u");
    assert_eq!(r.kitty(), kmode(D | E | A));
    assert_eq!(r.query("\x1b[?u"), "\x1b[?7u");
    r.feed("\x1b[=1;3u");
    assert_eq!(r.kitty(), kmode(E | A));
    r.feed("\x1b[=16;1u");
    assert_eq!(r.kitty(), kmode(T));
    r.feed("\x1b[=3u");
    assert_eq!(r.kitty(), kmode(D | E));
    // Removing more entries than the stack holds empties it.
    r.feed("\x1b[>1u\x1b[>2u\x1b[<9u");
    assert_eq!(r.kitty(), TermMode::empty());
    assert_eq!(r.query("\x1b[?u"), "\x1b[?0u");
}

#[test]
fn term_keyboard_stacks_are_per_screen() {
    let mut r = Rig::new();
    r.feed("\x1b[>1u");
    assert_eq!(r.kitty(), kmode(D));
    r.feed("\x1b[?1049h");
    assert_eq!(r.kitty(), TermMode::empty());
    r.feed("\x1b[>8u");
    assert_eq!(r.kitty(), kmode(R));
    r.feed("\x1b[?1049l");
    assert_eq!(r.kitty(), kmode(D));
}

#[test]
fn term_keyboard_disabled_by_config() {
    let mut r = Rig::new();
    r.term.set_options(Config::default());
    r.feed("\x1b[>1u");
    assert_eq!(r.kitty(), TermMode::empty());
    assert_eq!(r.query("\x1b[?u"), "");
}

#[test]
fn term_modify_other_keys_and_mouse_modes() {
    let mut r = Rig::new();
    let mode = |r: &Rig| *r.term.mode();
    assert_eq!(modify_other_level(mode(&r)), 0);
    r.feed("\x1b[>4;2m");
    assert_eq!(modify_other_level(mode(&r)), 2);
    assert_eq!(r.query("\x1b[?4m"), "\x1b[>4;2m");
    r.feed("\x1b[>4;1m");
    assert_eq!(modify_other_level(mode(&r)), 1);
    assert_eq!(r.query("\x1b[?4m"), "\x1b[>4;1m");
    r.feed("\x1b[>4;0m");
    assert_eq!(modify_other_level(mode(&r)), 0);
    assert_eq!(r.query("\x1b[?4m"), "\x1b[>4;0m");

    r.feed("\x1b[?9h");
    assert!(mode(&r).contains(TermMode::MOUSE_X10));
    r.feed("\x1b[?1000h");
    assert!(
        mode(&r).contains(TermMode::MOUSE_REPORT_CLICK) && !mode(&r).contains(TermMode::MOUSE_X10)
    );
    r.feed("\x1b[?1006h");
    assert!(mode(&r).contains(TermMode::SGR_MOUSE));
    r.feed("\x1b[?1016h");
    assert!(
        mode(&r).contains(TermMode::SGR_PIXEL_MOUSE) && !mode(&r).contains(TermMode::SGR_MOUSE)
    );
    r.feed("\x1b[?1005h");
    assert!(
        mode(&r).contains(TermMode::UTF8_MOUSE) && !mode(&r).contains(TermMode::SGR_PIXEL_MOUSE)
    );
    r.feed("\x1b[?1016h\x1b[?1016l");
    assert!(!mode(&r).contains(TermMode::SGR_PIXEL_MOUSE));
    r.feed("\x1b[?1000l");
    assert!(!mode(&r).intersects(TermMode::MOUSE_MODE));

    // End-to-end sequences: the real terminal drives the encoder.
    r.feed("\x1b[?1003h\x1b[?1006h");
    assert_eq!(
        encode_mouse(MouseEvent::Motion(None), 3, 1, Mods(0), mode(&r)).unwrap(),
        b"\x1b[<35;4;2M"
    );
    r.feed("\x1b[>1u");
    let m = mode(&r);
    assert_eq!(
        encode_key(&Key::Text("a".into()), Mods(Mods::CTRL), m).unwrap(),
        b"\x1b[97;5u"
    );
}
