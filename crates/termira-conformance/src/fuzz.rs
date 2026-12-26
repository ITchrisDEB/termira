//! Bodies of the fuzzing targets, shared between `fuzz/` (cargo-fuzz, libFuzzer) and the deterministic
//! fuzzer in `tests/fuzz_deterministe.rs`. Each function takes arbitrary bytes,
//! must never panic, and checks invariants (cursor inside the screen, base64 round trip,
//! bounds of mini-regex matches).

use termira_term::b64;
use termira_term::minire::Regex;
use termira_term::term::{Config, Osc52};
use termira_term::vte::{Params, Parser, Perform};

use termira_term::grid::Dimensions;

use crate::{Size, T};

/// Perform that only counts, to exercise the parser alone.
#[derive(Default)]
struct Compteur {
    n: usize,
}

impl Perform for Compteur {
    fn print(&mut self, _c: char) {
        self.n += 1;
    }
    fn execute(&mut self, _b: u8) {
        self.n += 1;
    }
    fn hook(&mut self, _p: &Params, _i: &[u8], _ig: bool, _a: char) {
        self.n += 1;
    }
    fn put(&mut self, _b: u8) {
        self.n += 1;
    }
    fn unhook(&mut self) {
        self.n += 1;
    }
    fn osc_dispatch(&mut self, p: &[&[u8]], _bell: bool) {
        self.n += p.len();
    }
    fn csi_dispatch(&mut self, p: &Params, _i: &[u8], _ig: bool, _a: char) {
        self.n += p.len();
    }
    fn esc_dispatch(&mut self, _i: &[u8], _ig: bool, _b: u8) {
        self.n += 1;
    }
}

/// Target 1: VT parser alone, in one block and then split into chunks of variable size.
pub fn parseur_vt(data: &[u8]) {
    let mut p = Parser::new();
    let mut c = Compteur::default();
    p.advance(&mut c, data);
    let mut p = Parser::new();
    let mut c = Compteur::default();
    let pas = 1 + data.first().copied().unwrap_or(0) as usize % 17;
    for morceau in data.chunks(pas) {
        p.advance(&mut c, morceau);
    }
}

/// Checks a terminal's invariants after processing.
fn invariants(t: &T) {
    let (l, c) = t.cursor();
    assert!(l < t.term.screen_lines(), "cursor off screen (row {l})");
    assert!(c < t.term.columns(), "cursor off screen (column {c})");
    for r in 0..t.term.screen_lines() {
        let _ = t.row(r);
    }
}

/// Target 2: full stream into a `Term`, with resizes driven by the data.
///
/// The first two bytes set the initial size; each `0xFF` byte followed by two bytes
/// resizes the terminal in the middle of the stream.
pub fn flux_complet(data: &[u8]) {
    let (cols, rows) = match data {
        [a, b, ..] => (2 + *a as usize % 120, 1 + *b as usize % 50),
        _ => (80, 24),
    };
    let cfg = Config { scrolling_history: 64, osc52: Osc52::CopyPaste, ..Config::default() };
    let mut t = T::with_config(cols, rows, cfg);
    let mut i = 2.min(data.len());
    let mut debut = i;
    while i < data.len() {
        if data[i] == 0xff && i + 2 < data.len() {
            t.feed_bytes(&data[debut..i]);
            let (c, r) = (2 + data[i + 1] as usize % 150, 1 + data[i + 2] as usize % 60);
            t.term.resize(Size(c, r));
            i += 3;
            debut = i;
            invariants(&t);
        } else {
            i += 1;
        }
    }
    t.feed_bytes(&data[debut.min(data.len())..]);
    invariants(&t);
    let _ = t.reply();
    let _ = t.take_events();
}

/// Target 3: OSC 52, 8, and 133 built around the supplied bytes, with both terminators.
pub fn osc_52_8_133(data: &[u8]) {
    let cfg = Config { osc52: Osc52::CopyPaste, ..Config::default() };
    let mut t = T::with_config(20, 5, cfg);
    for prefixe in ["\x1b]52;c;", "\x1b]52;;", "\x1b]52;p;", "\x1b]8;;", "\x1b]8;id=a:b;", "\x1b]133;", "\x1b]7;"] {
        for fin in [&b"\x07"[..], &b"\x1b\\"[..]] {
            t.feed(prefixe);
            t.feed_bytes(data);
            t.feed_bytes(fin);
            t.feed("text");
            invariants(&t);
        }
    }
    let _ = t.reply();
    let _ = t.take_events();
    assert!(t.term.marks.len() <= 4096 + 1);
}

/// Target 4: base64 decoder (never panics; exact round trip for the encoder).
pub fn base64(data: &[u8]) {
    let _ = b64::decode(data);
    let encode = b64::encode(data);
    assert_eq!(b64::decode(&encode).as_deref(), Ok(data), "base64 round trip broken");
}

/// Target 5: mini-regex. Bytes up to the first 0 form the pattern, the rest the text.
pub fn minire(data: &[u8]) {
    let coupe = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    let motif: String = String::from_utf8_lossy(&data[..coupe.min(96)]).into_owned();
    let texte: Vec<char> =
        String::from_utf8_lossy(&data[(coupe + 1).min(data.len())..]).chars().take(256).collect();
    let Ok(re) = Regex::new(&motif) else { return };
    for (s, e) in re.find_all(&texte) {
        assert!(s <= e && e <= texte.len(), "match out of bounds ({s},{e})");
    }
    let _ = re.is_match(&String::from_utf8_lossy(&data[..coupe]));
    let echappe = Regex::escape(&String::from_utf8_lossy(&data[..coupe]));
    assert!(Regex::new(&echappe).is_ok(), "escape() must produce a valid pattern");
}

/// Small deterministic xorshift64* generator.
pub struct Alea(pub u64);

impl Alea {
    pub fn suivant(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn sous(&mut self, n: usize) -> usize {
        (self.suivant() % n.max(1) as u64) as usize
    }
}

/// Fragments that push the parser into its rare states.
const MORCEAUX: &[&[u8]] = &[
    b"\x1b[", b"\x1b]", b"\x1bP", b"\x1b_", b"\x1b^", b"\x1bX", b"\x1b\\", b"\x07", b"\x18", b"\x1a", b"\x1b", b"\x9b", b"\x9d", b"\x9c",
    b"0", b"1", b"9", b";", b":", b"?", b">", b"$", b"!", b"\"", b" ", b"m", b"H", b"J", b"K", b"r", b"s", b"h", b"l", b"p", b"t", b"q",
    b"\x1b[38;2;1;2;3m", b"\x1b[48:5:200m", b"\x1b[4:3m", b"\x1b[?1049h", b"\x1b[?1049l", b"\x1b[?2026h", b"\x1b[?2026l", b"\x1b[2J",
    b"\x1b[999;999H", b"\x1b[100000000;1H", b"\x1b[5;3r", b"\x1b[L", b"\x1b[M", b"\x1b[@", b"\x1b[P", b"\x1b[X", b"\x1b#8", b"\x1bc",
    b"\x1b(0", b"\x0e", b"\x0f", b"\x1b]52;c;aGVsbG8=\x07", b"\x1b]52;c;?\x07", b"\x1b]8;;http://x\x07", b"\x1b]133;A\x07", b"\x1b]4;1;?\x07",
    // Added extensions: sized text (OSC 66), file transfer (OSC 5113), multiple cursors, unscrolling, Kitty graphics, margins.
    b"\x1b]66;s=2;ab\x07", b"\x1b]66;w=2:n=1:d=2;x\x1b\\", b"\x1b]66;s=7:w=7;\x07", b"\x1b]66;s=3:x=1;z\x07", b"\x1b]66;;plain\x07",
    b"\x1b]5113;ac=send;id=a\x07", b"\x1b]5113;ac=file;id=a;fid=f;n=L3RtcC94\x1b\\", b"\x1b]5113;ac=data;id=a;fid=f;d=AQID\x07", b"\x1b]5113;ac=finish;id=a\x07",
    b"\x1b[>1;2:1:1;4:1:1:3:3 q", b"\x1b[>0;4 q", b"\x1b[> q", b"\x1b[>100 q", b"\x1b[>40;2:1:2:3 q", b"\x1b[5+T", b"\x1b[99999+T",
    b"\x1b_Ga=T,f=32,s=1,v=1,i=1;/wAA/w==\x1b\\", b"\x1b_Ga=f,i=1,f=32,s=1,v=1,z=10;AAAAAA==\x1b\\", b"\x1b_Ga=a,i=1,s=3,v=1\x1b\\", b"\x1b_Ga=d\x1b\\",
    b"\x1b[?69h", b"\x1b[3;6s", b"\x1b[?69l", b"\x1b[?25l", b"\x1b[?25h",
    "漢".as_bytes(), "😀".as_bytes(), "e\u{301}".as_bytes(), b"\xc3", b"\xe6\xbc", b"\xff", b"\x00", b"abc", b"\r\n", b"\t", b"\x08",
];

/// Random input of `len` bytes mixing structured fragments and raw bytes.
pub fn entree(r: &mut Alea, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        if r.sous(5) == 0 {
            out.push(r.suivant() as u8);
        } else {
            out.extend_from_slice(MORCEAUX[r.sous(MORCEAUX.len())]);
        }
    }
    out
}

// ---------- Non-VT protocols (bodies shared with `fuzz/` and `tests/fuzz_protocoles.rs`) ----------

/// tmux control mode: stream fed in chunks of variable size; must not panic and must not produce more events than bytes.
pub fn tmux_controle(data: &[u8]) {
    let mut p = termira_tmux::parser::ControlParser::new(termira_tmux::limits::Limits::default());
    let mut n = 0usize;
    for chunk in data.chunks(1 + data.len() / 7) {
        p.feed(chunk, &mut |_| n += 1);
    }
    assert!(n <= data.len() + 8, "more events than bytes");
}

/// File transfer: command parsing (arbitrary text); the state machine is fuzzed by `tests/fuzz_protocoles.rs`.
pub fn transfert(data: &[u8]) {
    let _ = termira_xfer::parse(&String::from_utf8_lossy(data));
}

/// Multiplexer daemon: frames and messages decoded from arbitrary bytes, bounded reads, round trip of a valid frame.
pub fn mux_cadres(data: &[u8]) {
    use termira_mux::codec::{encode_frame, read_frame, Frame};
    use termira_mux::proto::{Msg, Request};
    if data.len() >= 5 {
        let f = Frame { ty: data[0], req: u32::from_le_bytes([data[1], data[2], data[3], data[4]]), body: data[5..].to_vec() };
        let _ = Request::decode(&f);
        let _ = Msg::decode(&f);
    }
    let mut cur = std::io::Cursor::new(data.to_vec());
    let _ = read_frame(&mut cur, 4096);
    let mut cur = std::io::Cursor::new(encode_frame(7, 9, data));
    let f = read_frame(&mut cur, 1 << 20).expect("an encoded frame reads back");
    assert_eq!((f.ty, f.req, f.body.as_slice()), (7, 9, data));
}

/// Graphics: Kitty command, PNG, and base64.
pub fn graphiques(data: &[u8]) {
    let _ = termira_gfx::kitty_cmd::Command::parse(data);
    let _ = termira_gfx::png::decode(data, &termira_gfx::png::PngLimits::default());
    let _ = termira_gfx::base64::decode(data);
}

/// TOML and JSON: the text (even invalid UTF-8) must never panic the parser.
pub fn toml_json(data: &[u8]) {
    let _ = termira_toml::parse(&String::from_utf8_lossy(data));
    let _ = termira_json::parse_bytes(data);
}

/// Title and status bar templates: expansion never panics, never returns a control, invisible or direction-changing
/// character, stays within `MAX_CHARS`, and gives the same text again for a template without variables. The values are
/// taken from the data too (hostile window titles, directories, branches). Also the kitty `tab_title_template` converter.
pub fn modeles(data: &[u8]) {
    use termira_config::template::{clean, expand, is_variable, uses, MAX_CHARS};
    let text = String::from_utf8_lossy(data);
    let (tpl, value) = text.split_once('\0').unwrap_or((&text, "x\u{1b}]0;\u{202e}y"));
    let out = expand(tpl, |n| is_variable(n).then(|| value.to_string()));
    assert!(out.chars().count() <= MAX_CHARS, "result longer than the bound");
    assert!(!out.chars().any(termira_unicode::is_hostile), "hostile character in the result");
    let none = expand(tpl, |_| None);
    assert_eq!(none, clean(tpl).chars().take(MAX_CHARS).collect::<String>(), "without values the template is kept (cleaned)");
    for v in ["title", "git_branch", "time"] {
        let _ = uses(tpl, v);
    }
    let (k, _) = termira_config::import::kitty::kitty_tab_template(tpl);
    assert!(!k.chars().any(termira_unicode::is_hostile), "hostile character in a converted kitty template");
}
