//! Test helpers: a simulated terminal fed with real OSC 133 sequences through the `Processor`.

use crate::blocks::Blocks;
use crate::model::BlockId;
use termira_term::event::VoidListener;
use termira_term::grid::Dimensions;
use termira_term::term::{Config, Term};
use termira_term::vte::ansi::{Processor, StdSyncHandler};

pub struct Sz(pub usize, pub usize);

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

pub struct Sim {
    pub term: Term<VoidListener>,
    proc: Processor<StdSyncHandler>,
}

pub const A: &str = "\x1b]133;A\x07";
pub const B: &str = "\x1b]133;B\x07";
pub const C: &str = "\x1b]133;C\x07";

pub fn d(code: i32) -> String {
    format!("\x1b]133;D;{code}\x07")
}

impl Sim {
    pub fn new(cols: usize, lines: usize, history: usize) -> Sim {
        let cfg = Config { scrolling_history: history, ..Config::default() };
        Sim { term: Term::new(cfg, &Sz(cols, lines), VoidListener), proc: Processor::new() }
    }

    pub fn std() -> Sim {
        Sim::new(80, 24, 1000)
    }

    pub fn feed(&mut self, s: &str) -> &mut Sim {
        self.proc.advance(&mut self.term, s.as_bytes());
        self
    }

    /// Prompt `$ `, typing of `cmd`, Enter, start of output.
    pub fn start(&mut self, cmd: &str) -> &mut Sim {
        self.feed(&format!("{A}$ {B}{cmd}\r\n{C}"))
    }

    /// Output (with a final newline) then end of command.
    pub fn finish(&mut self, out: &str, code: i32) -> &mut Sim {
        let nl = if out.is_empty() { String::new() } else { format!("{out}\r\n") };
        self.feed(&format!("{nl}{}", d(code)))
    }

    /// One complete command.
    pub fn run(&mut self, cmd: &str, out: &str, code: i32) -> &mut Sim {
        self.start(cmd).finish(out, code)
    }

    pub fn blocks(&self) -> Blocks<'_, VoidListener> {
        Blocks::with_now(&self.term, 1_000_000)
    }

    /// Identifiers of the launched commands.
    pub fn ids(&self) -> Vec<BlockId> {
        self.blocks().commands().map(|b| b.id).collect()
    }

    /// Resizes (reflow of the `Term`).
    pub fn resize(&mut self, cols: usize, lines: usize) {
        self.term.resize(Sz(cols, lines));
    }

    /// Imposes deterministic timestamps: mark `i` arrives at `t0 + i * step` ms.
    pub fn set_times(&mut self, t0: u64, step: u64) {
        for (i, m) in self.term.marks.iter_mut().enumerate() {
            m.time_ms = t0 + i as u64 * step;
        }
    }
}
