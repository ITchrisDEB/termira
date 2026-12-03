//! Parser robustness: no input may panic, and splitting the stream into blocks
//! must not change the result (resumption of cut sequences and cut UTF-8).

use termira_term::event::VoidListener;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line, Point};
use termira_term::term::{Config, Term};
use termira_term::vte::ansi::{Processor, StdSyncHandler};

struct Sz(usize, usize);
impl Dimensions for Sz {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Bytes biased toward escape sequences and UTF-8 so rare states are hit.
fn noise(r: &mut Rng, len: usize) -> Vec<u8> {
    noise_with(r, len, true)
}

/// `invalid`: mixes in invalid UTF-8 bytes (the upstream parser treats them differently depending on the split).
fn noise_with(r: &mut Rng, len: usize, invalid: bool) -> Vec<u8> {
    const PIECES: &[&[u8]] = &[
        b"\x1b[", b"\x1b]", b"\x1bP", b"\x1b_", b"\x1b^", b"\x1b(0", b"\x1b[?1049h", b"\x1b[?1049l", b"\x1b[2J", b"\x1b[H", b"\x1b[999;999H",
        b"\x1b[38;2;1;2;3m", b"\x1b[48;5;200m", b"\x1b[0m", b"\x1b]8;;http://x\x07", b"\x1b]52;c;aGVsbG8=\x07", b"\x1b]133;A\x07", b"\x1b]7;file://h/tmp\x07",
        b"\x07", b"\x08", b"\x09", b"\x0a", b"\x0d", b"\x0e", b"\x0f", b"\x1b[1;1;1;1$z", b"\x1b[?2026h", b"\x1b[?2026l", b"\x1b[4h", b"\x1b[20h",
        "漢".as_bytes(), "😀".as_bytes(), "é".as_bytes(), b"\xc3", b"\xe6\xbc", b"\xff", b"\x1b[5;3r", b"\x1b[L", b"\x1b[M", b"\x1b[@", b"\x1b[P",
        b"\x1b[3J", b"\x1b[c", b"\x1b[>c", b"\x1b[6n", b"\x1bc", b"\x1b[?1000h", b"\x1b[?1006h", b"\x1b#8", b"\x1b[100000000;1H",
    ];
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        if invalid && r.below(3) == 0 {
            out.push(r.next() as u8);
        } else {
            let p = PIECES[r.below(PIECES.len())];
            if invalid || std::str::from_utf8(p).is_ok() {
                out.extend_from_slice(p);
            }
        }
    }
    out
}

fn screen_text(t: &Term<VoidListener>) -> String {
    let mut s = String::new();
    for l in 0..t.screen_lines() as i32 {
        for c in 0..t.columns() {
            s.push(t.grid()[Point::new(Line(l), Column(c))].c);
        }
        s.push('\n');
    }
    s
}

#[test]
fn random_input_never_panics() {
    let mut r = Rng(0x9E3779B97F4A7C15);
    for round in 0..300 {
        let (cols, rows) = [(80, 24), (2, 1), (2, 3), (200, 50), (17, 5)][round % 5];
        let mut t = Term::new(Config { scrolling_history: 200, ..Config::default() }, &Sz(cols, rows), VoidListener);
        let mut p: Processor<StdSyncHandler> = Processor::new();
        for _ in 0..8 {
            let len = 1 + r.below(2000);
            let data = noise(&mut r, len);
            p.advance(&mut t, &data);
            if r.below(4) == 0 {
                t.resize(Sz(2 + r.below(120), 1 + r.below(60)));
            }
        }
        let _ = screen_text(&t);
    }
}

#[test]
fn chunking_does_not_change_the_result() {
    let mut r = Rng(0xDEADBEEFCAFEF00D);
    for _ in 0..200 {
        let data = noise_with(&mut r, 1500, false);
        let mut a = Term::new(Config::default(), &Sz(60, 20), VoidListener);
        let mut pa: Processor<StdSyncHandler> = Processor::new();
        pa.advance(&mut a, &data);
        let mut b = Term::new(Config::default(), &Sz(60, 20), VoidListener);
        let mut pb: Processor<StdSyncHandler> = Processor::new();
        let mut i = 0;
        while i < data.len() {
            let n = (1 + r.below(7)).min(data.len() - i);
            pb.advance(&mut b, &data[i..i + n]);
            i += n;
        }
        assert_eq!(screen_text(&a), screen_text(&b), "splitting the stream changed the screen");
    }
}
