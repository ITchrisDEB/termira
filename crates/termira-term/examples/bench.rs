//! Reference measurements of the core: parse throughput, latency of a small write, scrollback memory.
//! Usage : cargo run --release -p termira-term --example bench

use std::time::Instant;

use termira_term::event::VoidListener;
use termira_term::grid::Dimensions;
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

fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok())).unwrap_or(0) * 4
}

fn workload(kind: &str, bytes: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes + 256);
    let mut i = 0u64;
    while out.len() < bytes {
        match kind {
            "ascii" => out.extend_from_slice(format!("line {i}: the quick brown fox jumps over the lazy dog 0123456789 abcdefghijklmnop\r\n").as_bytes()),
            "sgr" => out.extend_from_slice(format!("\x1b[3{}m\x1b[1mword{i}\x1b[0m \x1b[38;2;{};{};{}mtruecolor\x1b[0m \x1b[48;5;{}m bg \x1b[0m ok\r\n", i % 8, i % 256, (i * 7) % 256, (i * 13) % 256, i % 256).as_bytes()),
            "unicode" => out.extend_from_slice(format!("漢字かな한글 émoji 😀 line {i} ünïcödé ─┼─ ░▒▓\r\n").as_bytes()),
            // vtebench-style loads: plain scrolling, scrolling inside a region, dense colored cells, cursor motion.
            "scrolling" => out.extend_from_slice(b"line\r\n"),
            "scrolling_in_region" => {
                if i == 0 {
                    out.extend_from_slice(b"\x1b[1;20r\x1b[20;1H");
                }
                out.extend_from_slice(b"\n");
            }
            "dense_cells" => out.extend_from_slice(format!("\x1b[38;5;{}mX\x1b[48;5;{}m.", i % 256, (i * 3) % 256).as_bytes()),
            "cursor_motion" => out.extend_from_slice(format!("\x1b[{};{}H\x1b[{};{}HX", 1 + i % 24, 1 + i % 80, 1 + (i * 7) % 24, 1 + (i * 11) % 80).as_bytes()),
            _ => unreachable!(),
        }
        i += 1;
    }
    out
}

fn main() {
    println!("# termira: core measurements (release profile)\n");
    println!("## Parse throughput (VT -> grid), 64 MiB per load, 64 KiB blocks\n");
    println!("| load | grid | throughput |");
    println!("|---|---|---|");
    for (cols, rows) in [(80, 24), (200, 50)] {
        for kind in ["ascii", "sgr", "unicode", "scrolling", "scrolling_in_region", "dense_cells", "cursor_motion"] {
            let data = workload(kind, 64 << 20);
            let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
            let mut p: Processor<StdSyncHandler> = Processor::new();
            let start = Instant::now();
            for chunk in data.chunks(1 << 16) {
                p.advance(&mut t, chunk);
            }
            let s = start.elapsed().as_secs_f64();
            println!("| {kind} | {cols}x{rows} | {:.0} MiB/s |", data.len() as f64 / (1 << 20) as f64 / s);
        }
    }

    println!("\n## Latency of a small write (1 byte, like the echo of a keystroke)\n");
    let mut t = Term::new(Config::default(), &Sz(80, 24), VoidListener);
    let mut p: Processor<StdSyncHandler> = Processor::new();
    let mut samples: Vec<u128> = Vec::with_capacity(200_000);
    for i in 0..200_000u32 {
        let b = [b'a' + (i % 26) as u8];
        let s = Instant::now();
        p.advance(&mut t, &b);
        samples.push(s.elapsed().as_nanos());
        if i % 70 == 69 {
            p.advance(&mut t, b"\r\n");
        }
    }
    samples.sort_unstable();
    let pct = |q: f64| samples[((samples.len() - 1) as f64 * q) as usize];
    println!("median {} ns, p99 {} ns, p99.9 {} ns (parse only; display latency depends on the screen and the compositor: not measured here)", pct(0.5), pct(0.99), pct(0.999));

    println!("\n## Scrollback memory\n");
    println!("| lines | added RSS | bytes per line |");
    println!("|---|---|---|");
    for lines in [10_000usize, 100_000, 1_000_000] {
        let before = rss_kib();
        let mut t = Term::new(Config { scrolling_history: lines, ..Config::default() }, &Sz(200, 50), VoidListener);
        let mut p: Processor<StdSyncHandler> = Processor::new();
        let mut buf = Vec::new();
        for i in 0..lines + 50 {
            buf.clear();
            buf.extend_from_slice(format!("log line {i}: some typical output with a few words in it, nothing fancy\r\n").as_bytes());
            p.advance(&mut t, &buf);
        }
        let after = rss_kib();
        let delta = after.saturating_sub(before) * 1024;
        println!("| {lines} | {} MiB | {} |", delta >> 20, delta / lines as u64);
        std::mem::forget(t);
    }
}
