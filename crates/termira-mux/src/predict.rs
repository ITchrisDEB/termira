//! Speculative local echo: show typed characters at once, underlined, until the server's
//! echo confirms them.
//!
//! The policy follows the published description of Mosh's prediction (Winstein and
//! Balakrishnan, "Mosh: An Interactive Remote Shell for Mobile Clients", USENIX ATC 2012):
//! predictions are grouped in *epochs*; a prediction is displayed only once a prediction of
//! the same or an earlier epoch has been confirmed by the server, so that a password prompt or
//! a full-screen program (which do not echo) never shows invented text; any key that is not a
//! plain printable character starts a new epoch. Mosh is GPL-3.0: no code is taken from it, this
//! is a fresh implementation of the idea (see `docs/SHARING.md`).
//!
//! The predictor is independent of rendering and of the transport: feed it what the user types
//! ([`Predictor::on_input`]) and the screen after each batch of server output
//! ([`Predictor::on_output`]); draw [`Predictor::overlay`] on top of the screen with underline.

use std::time::{Duration, Instant};

use termira_term::event::EventListener;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line};
use termira_term::term::{Term, TermMode};

/// When predictions are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredictMode {
    Never,
    /// Only when the measured echo delay is noticeable.
    Adaptive,
    Always,
}

/// What the predictor needs to know about the screen as the server last drew it.
pub trait Screen {
    fn size(&self) -> (u16, u16);
    /// (row, column) of the cursor.
    fn cursor(&self) -> (u16, u16);
    fn char_at(&self, row: u16, col: u16) -> char;
    /// Full-screen application (alternate screen): nothing is predicted.
    fn alt_screen(&self) -> bool;
}

impl<L: EventListener> Screen for Term<L> {
    fn size(&self) -> (u16, u16) {
        (self.columns() as u16, self.screen_lines() as u16)
    }
    fn cursor(&self) -> (u16, u16) {
        let p = self.grid().cursor.point;
        (p.line.0.max(0) as u16, p.column.0 as u16)
    }
    fn char_at(&self, row: u16, col: u16) -> char {
        self.grid()[Line(row as i32)][Column(col as usize)].c
    }
    fn alt_screen(&self) -> bool {
        self.mode().contains(TermMode::ALT_SCREEN)
    }
}

/// A character to draw (underlined) over the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overlay {
    pub row: u16,
    pub col: u16,
    pub ch: char,
}

#[derive(Debug, Clone)]
struct Pred {
    row: u16,
    col: u16,
    ch: char,
    epoch: u64,
    at: Instant,
}

/// Echo delay above which `Adaptive` starts to show predictions, and below which it stops.
const SHOW_ABOVE: Duration = Duration::from_millis(30);
const HIDE_BELOW: Duration = Duration::from_millis(20);
/// A prediction that the server never confirmed is dropped after this delay.
const EXPIRE: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct Predictor {
    mode: PredictMode,
    preds: Vec<Pred>,
    epoch: u64,
    /// Highest epoch with a confirmed prediction.
    confirmed: Option<u64>,
    srtt: Option<Duration>,
    showing: bool,
    /// Counters for tests and statistics.
    pub stats: Stats,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub confirmed: u32,
    pub wrong: u32,
    pub expired: u32,
}

fn predictable(c: char) -> bool {
    c.is_ascii_graphic() || c == ' ' || ('\u{a1}'..='\u{24f}').contains(&c)
}

impl Predictor {
    pub fn new(mode: PredictMode) -> Predictor {
        Predictor { mode, preds: vec![], epoch: 0, confirmed: None, srtt: None, showing: false, stats: Stats::default() }
    }

    pub fn set_mode(&mut self, mode: PredictMode) {
        self.mode = mode;
        if mode == PredictMode::Never {
            self.reset();
        }
    }

    /// Forget everything (resize, reconnection, pane change).
    pub fn reset(&mut self) {
        self.preds.clear();
        self.confirmed = None;
        self.epoch += 1;
    }

    pub fn echo_delay(&self) -> Option<Duration> {
        self.srtt
    }

    fn next_pos(&self, screen: &dyn Screen) -> (u16, u16) {
        self.preds.last().map(|p| (p.row, p.col + 1)).unwrap_or_else(|| screen.cursor())
    }

    /// The user typed `data` (bytes sent to the server).
    pub fn on_input(&mut self, data: &[u8], screen: &dyn Screen, now: Instant) {
        if self.mode == PredictMode::Never {
            return;
        }
        if screen.alt_screen() {
            self.reset();
            return;
        }
        let (cols, _) = screen.size();
        for c in String::from_utf8_lossy(data).chars() {
            if predictable(c) {
                let (row, col) = self.next_pos(screen);
                if col + 1 >= cols {
                    // End of line: wrapping depends on the application, do not guess.
                    self.epoch += 1;
                    continue;
                }
                self.preds.push(Pred { row, col, ch: c, epoch: self.epoch, at: now });
            } else if (c == '\u{7f}' || c == '\u{8}') && self.preds.last().is_some_and(|p| p.epoch == self.epoch) {
                // Erasing a character that has not been echoed yet: it never existed.
                self.preds.pop();
            } else {
                // Enter, Tab, arrows, control keys, escape sequences: the server decides what happens.
                self.epoch += 1;
            }
        }
    }

    /// The screen was updated with server output.
    pub fn on_output(&mut self, screen: &dyn Screen, now: Instant) {
        let cur = screen.cursor();
        let mut wrong = false;
        let mut i = 0;
        while i < self.preds.len() {
            let p = &self.preds[i];
            let passed = cur >= (p.row, p.col + 1);
            if passed && screen.char_at(p.row, p.col) == p.ch {
                let delay = now.saturating_duration_since(p.at);
                self.srtt = Some(match self.srtt {
                    Some(s) => (s * 7 + delay) / 8,
                    None => delay,
                });
                self.confirmed = Some(self.confirmed.map_or(p.epoch, |e| e.max(p.epoch)));
                self.stats.confirmed += 1;
                self.preds.remove(i);
            } else if passed {
                wrong = true;
                break;
            } else if now.saturating_duration_since(p.at) > EXPIRE {
                self.stats.expired += 1;
                wrong = true;
                break;
            } else {
                i += 1;
            }
        }
        if wrong {
            self.stats.wrong += 1;
            // The server did not echo what we guessed: what follows is suspect too, and the
            // display stays hidden until a new prediction is confirmed.
            self.preds.clear();
            self.confirmed = None;
            self.epoch += 1;
        }
        match (self.srtt, self.showing) {
            (Some(s), false) if s >= SHOW_ABOVE => self.showing = true,
            (Some(s), true) if s < HIDE_BELOW => self.showing = false,
            _ => {}
        }
    }

    /// Characters to draw underlined now.
    pub fn overlay(&self) -> Vec<Overlay> {
        let on = match self.mode {
            PredictMode::Never => false,
            PredictMode::Always => true,
            PredictMode::Adaptive => self.showing,
        };
        match (on, self.confirmed) {
            (true, Some(ok)) => self.preds.iter().filter(|p| p.epoch <= ok).map(|p| Overlay { row: p.row, col: p.col, ch: p.ch }).collect(),
            _ => vec![],
        }
    }

    /// Where the cursor will be once the predictions are confirmed (only meaningful when displayed).
    pub fn cursor(&self) -> Option<(u16, u16)> {
        self.overlay().last().map(|o| (o.row, o.col + 1))
    }

    pub fn pending(&self) -> usize {
        self.preds.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        cols: u16,
        cur: (u16, u16),
        text: Vec<char>,
        alt: bool,
    }
    impl Fake {
        fn new() -> Fake {
            Fake { cols: 20, cur: (0, 2), text: "$ ".chars().chain(std::iter::repeat_n(' ', 18)).collect(), alt: false }
        }
        fn echo(&mut self, s: &str) {
            for c in s.chars() {
                self.text[self.cur.1 as usize] = c;
                self.cur.1 += 1;
            }
        }
    }
    impl Screen for Fake {
        fn size(&self) -> (u16, u16) {
            (self.cols, 1)
        }
        fn cursor(&self) -> (u16, u16) {
            self.cur
        }
        fn char_at(&self, _: u16, col: u16) -> char {
            self.text[col as usize]
        }
        fn alt_screen(&self) -> bool {
            self.alt
        }
    }

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn rien_avant_la_premiere_confirmation() {
        let mut s = Fake::new();
        let mut p = Predictor::new(PredictMode::Always);
        let t = t0();
        p.on_input(b"ab", &s, t);
        assert!(p.overlay().is_empty(), "first epoch is tentative");
        s.echo("ab");
        p.on_output(&s, t + Duration::from_millis(100));
        assert_eq!(p.stats.confirmed, 2);
        p.on_input(b"c", &s, t);
        assert_eq!(p.overlay(), vec![Overlay { row: 0, col: 4, ch: 'c' }]);
        assert_eq!(p.cursor(), Some((0, 5)));
    }

    #[test]
    fn pas_d_echo_pas_d_affichage_mot_de_passe() {
        let s = Fake::new();
        let mut p = Predictor::new(PredictMode::Always);
        let t = t0();
        p.on_input(b"hunter2", &s, t);
        p.on_output(&s, t + Duration::from_millis(50));
        assert!(p.overlay().is_empty());
        p.on_output(&s, t + Duration::from_secs(3));
        assert_eq!(p.stats.expired, 1);
        assert_eq!(p.pending(), 0);
    }

    #[test]
    fn mauvaise_prediction_effacee() {
        let mut s = Fake::new();
        let mut p = Predictor::new(PredictMode::Always);
        let t = t0();
        p.on_input(b"a", &s, t);
        s.echo("a");
        p.on_output(&s, t);
        p.on_input(b"b", &s, t);
        assert_eq!(p.overlay().len(), 1);
        // The server prints something else at that position (completion, error message...).
        s.echo("Z");
        p.on_output(&s, t);
        assert!(p.overlay().is_empty());
        assert_eq!(p.stats.wrong, 1);
    }

    #[test]
    fn entree_nouvelle_epoque_et_ecran_plein() {
        let mut s = Fake::new();
        let mut p = Predictor::new(PredictMode::Always);
        let t = t0();
        p.on_input(b"a", &s, t);
        s.echo("a");
        p.on_output(&s, t);
        p.on_input(b"\rb", &s, t);
        assert!(p.overlay().is_empty(), "new epoch: hidden until confirmed");
        s.alt = true;
        p.on_input(b"x", &s, t);
        assert_eq!(p.pending(), 0);
    }

    #[test]
    fn effacement_retire_la_prediction() {
        let mut s = Fake::new();
        let mut p = Predictor::new(PredictMode::Always);
        let t = t0();
        p.on_input(b"a", &s, t);
        s.echo("a");
        p.on_output(&s, t);
        p.on_input(b"bc\x7f", &s, t);
        assert_eq!(p.overlay().iter().map(|o| o.ch).collect::<String>(), "b");
    }

    #[test]
    fn adaptatif_selon_le_delai() {
        let mut s = Fake::new();
        let mut p = Predictor::new(PredictMode::Adaptive);
        let t = t0();
        p.on_input(b"a", &s, t);
        s.echo("a");
        p.on_output(&s, t + Duration::from_millis(5));
        p.on_input(b"b", &s, t);
        assert!(p.overlay().is_empty(), "fast link: no display");
        s.echo("b");
        p.on_output(&s, t + Duration::from_millis(5));
        // Slow link.
        let mut p = Predictor::new(PredictMode::Adaptive);
        let mut s = Fake::new();
        p.on_input(b"a", &s, t);
        s.echo("a");
        p.on_output(&s, t + Duration::from_millis(200));
        p.on_input(b"b", &s, t);
        assert_eq!(p.overlay().len(), 1);
        assert!(p.echo_delay().unwrap() >= SHOW_ABOVE);
    }

    #[test]
    fn jamais_et_fin_de_ligne() {
        let s = Fake::new();
        let mut p = Predictor::new(PredictMode::Never);
        p.on_input(b"abc", &s, t0());
        assert_eq!(p.pending(), 0);
        let mut p = Predictor::new(PredictMode::Always);
        p.on_input(&[b'x'; 40], &s, t0());
        assert!(p.pending() < 20);
    }
}
