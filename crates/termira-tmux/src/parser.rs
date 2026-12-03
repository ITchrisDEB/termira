//! Control-mode stream parser (bytes -> [`Event`]), robust and panic-free.
//!
//! Format (tmux(1) manual page, CONTROL MODE; "Control Mode" wiki): a reply block is
//! `%begin t n f`, output lines, then `%end t n f` or `%error t n f`; notifications
//! never appear inside a block.
//!
//! Protections (each tested in `tests/securite.rs` or below):
//! * **Forged replies**: inside a block, only the `%end`/`%error` line carrying the same
//!   time and number as the `%begin` closes it; every other line (even one starting with `%`,
//!   such as the `%0 40x24` lines from `list-panes`) is reply text and is never interpreted. Outside a block,
//!   a stray `%end`/`%error` is rejected (`Event::Stray`) and has no effect.
//! * **Memory**: a line is limited to `Limits::max_line` (the rest up to `\n` is discarded,
//!   `Event::Overflow`), a block body is limited to `Limits::max_block` (block marked `truncated`).
//! * **Non-`%` lines** outside a block: discarded (`Event::Stray`).
//! * The DCS introducer `ESC P 1000 p` (start) and the terminator `ESC \` (after `%exit`) emitted by
//!   `tmux -CC` are recognized and absorbed.

use crate::limits::Limits;
use crate::notify::{parse_notification, Notification};

/// Reply to a command (a `%begin`..`%end`/`%error` block).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub time: i64,
    pub number: u64,
    pub flags: String,
    /// `false` if the block ended with `%error`.
    pub ok: bool,
    /// Body (lines separated by `\n`, without a trailing `\n`).
    pub body: Vec<u8>,
    /// True if the body exceeded `max_block` and was truncated.
    pub truncated: bool,
}

/// What the parser extracts from the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Notification(Notification),
    Reply(Reply),
    /// Rejected line (outside a block: stray `%end` or arbitrary text). `prefix`: a bounded prefix.
    Stray { prefix: String },
    /// Known `%…` line that is malformed, or an invalid `%begin`.
    Malformed { prefix: String },
    /// A line exceeded `max_line` and was discarded.
    Overflow,
    /// The stream ended inside an unfinished block (see [`ControlParser::finish`]).
    Aborted,
}

/// Cumulative counters (diagnostics).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub lines: u64,
    pub overflows: u64,
    pub malformed: u64,
    pub stray: u64,
    pub truncated_blocks: u64,
}

struct Block {
    time: i64,
    number: u64,
    flags: String,
    body: Vec<u8>,
    truncated: bool,
}

/// Incremental parser: feed it the bytes read, in chunks of any size.
pub struct ControlParser {
    limits: Limits,
    buf: Vec<u8>,
    discarding: bool,
    block: Option<Block>,
    started: bool,
    pub stats: Stats,
}

const DCS_ENTRY: &[u8] = b"\x1bP1000p";
const ST: &[u8] = b"\x1b\\";

fn prefix(line: &[u8]) -> String {
    let n = line.len().min(48);
    String::from_utf8_lossy(&line[..n]).chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// `%begin|%end|%error t n f` -> (t, n, f). Exactly 3 arguments.
fn guard(rest: &[u8]) -> Option<(i64, u64, String)> {
    let s = std::str::from_utf8(rest).ok()?;
    let mut it = s.split(' ');
    let t = it.next()?.parse::<i64>().ok()?;
    let n = it.next()?.parse::<u64>().ok()?;
    let f = it.next()?;
    if it.next().is_some() || f.len() > 16 || !f.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some((t, n, f.to_string()))
}

impl ControlParser {
    pub fn new(limits: Limits) -> Self {
        ControlParser { limits, buf: Vec::new(), discarding: false, block: None, started: false, stats: Stats::default() }
    }

    /// True if a reply is currently being read.
    pub fn in_block(&self) -> bool {
        self.block.is_some()
    }

    /// Feeds the parser; `sink` receives each complete event.
    pub fn feed(&mut self, data: &[u8], sink: &mut dyn FnMut(Event)) {
        for &b in data {
            if b == b'\n' {
                if self.discarding {
                    self.discarding = false;
                } else {
                    let line = std::mem::take(&mut self.buf);
                    self.line(&line, sink);
                    self.buf = line;
                    self.buf.clear();
                }
            } else if !self.discarding {
                if self.buf.len() >= self.limits.max_line {
                    self.buf.clear();
                    self.discarding = true;
                    self.stats.overflows += 1;
                    sink(Event::Overflow);
                } else {
                    self.buf.push(b);
                }
            }
        }
    }

    /// End of stream: an unfinished block produces `Event::Aborted` (a partial reply is never
    /// presented as complete).
    pub fn finish(&mut self, sink: &mut dyn FnMut(Event)) {
        self.buf.clear();
        self.discarding = false;
        if self.block.take().is_some() {
            sink(Event::Aborted);
        }
    }

    fn line(&mut self, raw: &[u8], sink: &mut dyn FnMut(Event)) {
        self.stats.lines += 1;
        let mut line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if !self.started {
            if let Some(r) = line.strip_prefix(DCS_ENTRY) {
                line = r;
            }
            self.started = true;
        }
        if let Some(b) = self.block.as_mut() {
            // Inside a block: only the matching guard closes it; everything else is body.
            let closes = |kw: &[u8]| -> Option<bool> {
                let rest = line.strip_prefix(kw)?.strip_prefix(b" ")?;
                let (t, n, _) = guard(rest)?;
                (t == b.time && n == b.number).then_some(kw == b"%end")
            };
            let end = closes(b"%end").or_else(|| closes(b"%error"));
            match end {
                Some(ok) => {
                    let b = self.block.take().expect("block present");
                    let mut body = b.body;
                    if body.last() == Some(&b'\n') {
                        body.pop();
                    }
                    if b.truncated {
                        self.stats.truncated_blocks += 1;
                    }
                    sink(Event::Reply(Reply { time: b.time, number: b.number, flags: b.flags, ok, body, truncated: b.truncated }));
                }
                None => {
                    if b.body.len() + line.len() + 1 > self.limits.max_block {
                        b.truncated = true;
                    } else {
                        b.body.extend_from_slice(line);
                        b.body.push(b'\n');
                    }
                }
            }
            return;
        }
        if line.is_empty() || line == ST {
            return;
        }
        if line == b"%begin" || line.starts_with(b"%begin ") {
            let rest = line.get(7..).unwrap_or(&[]);
            match guard(rest) {
                Some((time, number, flags)) => {
                    self.block = Some(Block { time, number, flags, body: Vec::new(), truncated: false });
                }
                None => {
                    self.stats.malformed += 1;
                    sink(Event::Malformed { prefix: prefix(line) });
                }
            }
            return;
        }
        if line.starts_with(b"%end") || line.starts_with(b"%error") {
            self.stats.stray += 1;
            sink(Event::Stray { prefix: prefix(line) });
            return;
        }
        match parse_notification(line, &self.limits) {
            Ok(n) => sink(Event::Notification(n)),
            Err(crate::notify::NotifyError::NotNotification) => {
                self.stats.stray += 1;
                sink(Event::Stray { prefix: prefix(line) });
            }
            Err(_) => {
                self.stats.malformed += 1;
                sink(Event::Malformed { prefix: prefix(line) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{PaneId, WindowId};

    fn run(chunks: &[&[u8]]) -> Vec<Event> {
        let mut p = ControlParser::new(Limits::default());
        let mut v = Vec::new();
        for c in chunks {
            p.feed(c, &mut |e| v.push(e));
        }
        v
    }

    #[test]
    fn bloc_simple_du_manuel() {
        let ev = run(&[b"%begin 1363006971 2 1\n0: ksh* (1 panes)\n%end 1363006971 2 1\n"]);
        assert_eq!(ev.len(), 1);
        match &ev[0] {
            Event::Reply(r) => {
                assert!(r.ok);
                assert_eq!((r.time, r.number), (1363006971, 2));
                assert_eq!(r.body, b"0: ksh* (1 panes)");
            }
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn erreur_et_crlf() {
        let ev = run(&[b"%begin 1 5 1\r\nparse error: unknown command: abcdef\r\n%error 1 5 1\r\n"]);
        assert!(matches!(&ev[0], Event::Reply(r) if !r.ok && r.body == b"parse error: unknown command: abcdef"));
    }

    #[test]
    fn decoupage_octet_par_octet() {
        let s = b"\x1bP1000p%begin 1 2 0\n%end 1 2 0\n%window-add @1\n%output %0 a\\012b\n%exit\n\x1b\\\n";
        let all = run(&[s]);
        let chunks: Vec<&[u8]> = s.chunks(1).collect();
        assert_eq!(run(&chunks), all);
        assert_eq!(all.len(), 4);
        assert_eq!(all[1], Event::Notification(Notification::WindowAdd(WindowId(1))));
        assert_eq!(all[2], Event::Notification(Notification::Output { pane: PaneId(0), data: b"a\nb".to_vec() }));
        assert_eq!(all[3], Event::Notification(Notification::Exit(None)));
    }

    #[test]
    fn lignes_percent_dans_un_bloc_sont_du_corps() {
        let ev = run(&[b"%begin 1 9 1\n%0 40x24 0 23\n%window-add @9\n%end 1 8 1\n%end 1 9 1\n"]);
        assert_eq!(ev.len(), 1);
        assert!(matches!(&ev[0], Event::Reply(r) if r.body == b"%0 40x24 0 23\n%window-add @9\n%end 1 8 1"));
    }

    #[test]
    fn garde_orpheline_rejetee() {
        let ev = run(&[b"%end 1 2 1\n%error 1 2 1\nbruit\n"]);
        assert!(ev.iter().all(|e| matches!(e, Event::Stray { .. })));
        assert_eq!(ev.len(), 3);
    }

    #[test]
    fn begin_mal_forme() {
        for l in ["%begin", "%begin x 1 1", "%begin 1 -1 1", "%begin 1 2", "%begin 1 2 3 4", "%begin 1 2 !"] {
            let ev = run(&[format!("{l}\n").as_bytes()]);
            assert!(matches!(ev[0], Event::Malformed { .. }), "{l}");
        }
    }

    #[test]
    fn ligne_trop_longue_jetee() {
        let mut p = ControlParser::new(Limits { max_line: 16, ..Limits::default() });
        let mut v = Vec::new();
        p.feed(b"%output %0 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n%window-add @2\n", &mut |e| v.push(e));
        assert_eq!(v[0], Event::Overflow);
        assert_eq!(v[1], Event::Notification(Notification::WindowAdd(WindowId(2))));
        assert_eq!(p.stats.overflows, 1);
    }

    #[test]
    fn bloc_tronque_et_abandonne() {
        let mut p = ControlParser::new(Limits { max_block: 20, ..Limits::default() });
        let mut v = Vec::new();
        p.feed(b"%begin 1 1 1\n0123456789\n0123456789\n0123456789\n%end 1 1 1\n", &mut |e| v.push(e));
        assert!(matches!(&v[0], Event::Reply(r) if r.truncated && r.body.len() <= 20));
        v.clear();
        p.feed(b"%begin 1 2 1\nx\n", &mut |e| v.push(e));
        assert!(p.in_block());
        p.finish(&mut |e| v.push(e));
        assert_eq!(v, vec![Event::Aborted]);
    }
}
