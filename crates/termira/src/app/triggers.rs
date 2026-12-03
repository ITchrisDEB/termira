//! Trigger engine: watching newly produced lines of a pane, applying
//! `[[triggers]]` rules (`minire` regex), highlights and rate limits.
//!
//! Watching without touching `session.rs`: on every `Wakeup`, the application locks the `Term`
//! and calls [`TriggerEngine::scan`]. Finished lines are those before the cursor
//! line; they are identified by an absolute number `scrolled_total + line`, stable when the
//! content scrolls. Only the part not yet seen is analysed. The alternate screen is ignored.
//! Known limit: a resize with reflow can shift these numbers (same limit as the
//! OSC 133 marks of `term/marks.rs`).

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use termira_config::theme::Rgb;
use termira_config::{TriggerAction, TriggerRule};
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line, Point};
use termira_term::minire::Regex;
use termira_term::search::{Match, logical_lines};
use termira_term::term::cell::Flags;
use termira_term::term::{Term, TermMode};

/// Finished lines analysed at most per pass (older ones are dropped beyond that).
pub const MAX_ROWS_PER_SCAN: i64 = 2000;
/// Highlights kept per pane.
pub const MAX_MARKS: usize = 2000;
/// Highlights of the same rule on the same line.
const MAX_MARKS_PER_LINE: usize = 20;
/// How long a rule that exceeds `max_per_minute` stays muted.
const MUTE_FOR: Duration = Duration::from_secs(60);

struct Compiled {
    rule: TriggerRule,
    re: Regex,
}

/// Highlight in absolute coordinates (line = `scrolled_total` + grid line).
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub start: (i64, usize),
    pub end: (i64, usize),
    pub fg: Rgb,
    pub bg: Rgb,
}

/// One firing for the application to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Fire {
    /// Index of the rule in the configuration.
    pub rule: usize,
    pub matched: String,
    /// The whole logical line.
    pub line: String,
}

#[derive(Default)]
pub struct Scan {
    pub fires: Vec<Fire>,
    /// Warnings to show the user (rule muted...).
    pub warnings: Vec<String>,
}

#[derive(Default)]
struct Limit {
    last: Option<Instant>,
    window: VecDeque<Instant>,
    muted_until: Option<Instant>,
}

#[derive(Default)]
struct PaneTrack {
    next_abs: Option<i64>,
    marks: Vec<Mark>,
    limits: HashMap<usize, Limit>,
}

pub struct TriggerEngine {
    src: Vec<TriggerRule>,
    rules: Vec<Option<Compiled>>,
    pub enabled: bool,
    panes: HashMap<u64, PaneTrack>,
}

impl Default for TriggerEngine {
    fn default() -> Self {
        TriggerEngine { src: vec![], rules: vec![], enabled: true, panes: HashMap::new() }
    }
}

/// Text of a message: `{match}` and `{name}`, with no control character, bounded.
pub fn render_message(tpl: &str, name: &str, matched: &str) -> String {
    let s = tpl.replace("{match}", matched).replace("{name}", name);
    s.chars().filter(|c| !c.is_control()).take(200).collect()
}

impl TriggerEngine {
    /// Recompiles if the configuration has changed. Returns the refused rules (invalid regex, or
    /// a `send` whose text matches its own regex: a certain loop).
    pub fn sync(&mut self, cfg: &[TriggerRule]) -> Vec<String> {
        if self.src == cfg {
            return vec![];
        }
        let mut warn = vec![];
        self.rules = cfg
            .iter()
            .map(|r| {
                if !r.enabled {
                    return None;
                }
                let re = match Regex::new(&r.regex) {
                    Ok(re) => re,
                    Err(e) => {
                        warn.push(format!("trigger `{}`: invalid regex ({e})", r.name));
                        return None;
                    }
                };
                if r.action == TriggerAction::Send {
                    let sent = termira_cli::unescape(r.text.as_deref().unwrap_or(""));
                    if re.is_match(sent.trim_end_matches(['\r', '\n'])) {
                        warn.push(format!("trigger `{}`: the text it sends matches its own regex (loop), rule disabled", r.name));
                        return None;
                    }
                }
                Some(Compiled { rule: r.clone(), re })
            })
            .collect();
        self.src = cfg.to_vec();
        warn
    }

    /// No compiled rule and no state to clean up.
    pub fn is_idle(&self) -> bool {
        self.src.is_empty() && self.panes.is_empty()
    }

    pub fn rule(&self, i: usize) -> Option<&TriggerRule> {
        self.rules.get(i).and_then(|r| r.as_ref()).map(|c| &c.rule)
    }

    /// Forgets panes that no longer exist.
    pub fn retain_panes(&mut self, alive: impl Fn(u64) -> bool) {
        self.panes.retain(|id, _| alive(*id));
    }

    /// Analyses finished lines that appeared since the last pass. `skip_existing`: do not
    /// analyse what is already there on the first pass (pane restored from a session).
    pub fn scan<T>(&mut self, id: u64, term: &Term<T>, profile: &str, skip_existing: bool, now: Instant) -> Scan {
        let mut out = Scan::default();
        if !self.enabled || term.mode().contains(TermMode::ALT_SCREEN) {
            return out;
        }
        let base = term.grid().scrolled_total as i64;
        let cur_abs = base + term.grid().cursor.point.line.0 as i64;
        let top_abs = base + term.topmost_line().0 as i64;
        let tr = self.panes.entry(id).or_default();
        let mut next = tr.next_abs.unwrap_or(if skip_existing { cur_abs } else { top_abs });
        next = next.max(top_abs).max(cur_abs - MAX_ROWS_PER_SCAN).min(cur_abs);
        tr.marks.retain(|m| m.end.0 >= top_abs);
        if next >= cur_abs {
            tr.next_abs = Some(cur_abs);
            return out;
        }
        let mut lines = logical_lines(term, Line((next - base) as i32), Line((cur_abs - 1 - base) as i32));
        // A line that continues onto the cursor line is not finished.
        let last_row = Line((cur_abs - 1 - base) as i32);
        let cols = term.columns();
        let wraps = cols > 0 && term.grid()[last_row][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        let mut done_to = cur_abs;
        if wraps && let Some(l) = lines.pop() {
            done_to = l.points.first().map_or(cur_abs, |p| base + p.line.0 as i64);
        }
        tr.next_abs = Some(done_to);
        for lg in &lines {
            for (ri, c) in self.rules.iter().enumerate() {
                let Some(c) = c else { continue };
                if c.rule.profile.as_deref().is_some_and(|p| p != profile) {
                    continue;
                }
                let found = c.re.find_all(&lg.chars);
                let mut per_line = 0;
                for (s, e) in found.into_iter().filter(|(s, e)| e > s) {
                    let matched: String = lg.chars[s..e].iter().collect();
                    if c.rule.action == TriggerAction::Highlight {
                        if per_line >= MAX_MARKS_PER_LINE {
                            break;
                        }
                        per_line += 1;
                        tr.marks.push(make_mark(&c.rule, base, lg.points[s], lg.points[e - 1]));
                        continue;
                    }
                    match allow(tr.limits.entry(ri).or_default(), &c.rule, now) {
                        Allow::Yes => out.fires.push(Fire { rule: ri, matched, line: lg.chars.iter().collect() }),
                        Allow::Tripped => out.warnings.push(format!("trigger `{}`: more than {} per minute, muted for 60 s", c.rule.name, c.rule.max_per_minute)),
                        Allow::No => {}
                    }
                    break; // a single firing per rule and per line
                }
            }
        }
        if tr.marks.len() > MAX_MARKS {
            let extra = tr.marks.len() - MAX_MARKS;
            tr.marks.drain(..extra);
        }
        out
    }

    /// Highlights of a pane in current grid coordinates (`base` = `scrolled_total`).
    pub fn marks(&self, id: u64, base: i64) -> Vec<(Match, Rgb, Rgb)> {
        let Some(tr) = self.panes.get(&id) else { return vec![] };
        let pt = |(row, col): (i64, usize)| Point::new(Line((row - base) as i32), Column(col));
        tr.marks.iter().map(|m| (Match { start: pt(m.start), end: pt(m.end) }, m.fg, m.bg)).collect()
    }

    pub fn mark_count(&self, id: u64) -> usize {
        self.panes.get(&id).map_or(0, |t| t.marks.len())
    }
}

fn make_mark(r: &TriggerRule, base: i64, s: Point, e: Point) -> Mark {
    let bg = r.bg.as_deref().and_then(Rgb::parse).unwrap_or(Rgb(0xff, 0xd5, 0x4a));
    let fg = r.fg.as_deref().and_then(Rgb::parse).unwrap_or(if bg.luminance() > 0.4 { Rgb(0x10, 0x10, 0x10) } else { Rgb(0xf5, 0xf5, 0xf5) });
    Mark { start: (base + s.line.0 as i64, s.column.0), end: (base + e.line.0 as i64, e.column.0), fg, bg }
}

enum Allow {
    Yes,
    No,
    /// Just exceeded `max_per_minute`: mute (a single alert).
    Tripped,
}

fn allow(l: &mut Limit, r: &TriggerRule, now: Instant) -> Allow {
    if l.muted_until.is_some_and(|t| now < t) {
        return Allow::No;
    }
    l.muted_until = None;
    if l.last.is_some_and(|t| now.duration_since(t) < Duration::from_millis(r.cooldown_ms as u64)) {
        return Allow::No;
    }
    while l.window.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60)) {
        l.window.pop_front();
    }
    if l.window.len() >= r.max_per_minute as usize {
        l.muted_until = Some(now + MUTE_FOR);
        return Allow::Tripped;
    }
    l.last = Some(now);
    l.window.push_back(now);
    Allow::Yes
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_term::event::VoidListener;
    use termira_term::term::Config;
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

    struct H {
        t: Term<VoidListener>,
        p: Processor<StdSyncHandler>,
    }
    impl H {
        fn new(cols: usize, rows: usize) -> H {
            H { t: Term::new(Config::default(), &Sz(cols, rows), VoidListener), p: Processor::new() }
        }
        fn feed(&mut self, s: &str) {
            self.p.advance(&mut self.t, s.as_bytes());
        }
    }

    fn rule(name: &str, re: &str, a: TriggerAction) -> TriggerRule {
        let mut r = TriggerRule::new(name, re, a);
        r.cooldown_ms = 0;
        r
    }

    fn engine(rules: Vec<TriggerRule>) -> TriggerEngine {
        let mut e = TriggerEngine::default();
        assert!(e.sync(&rules).is_empty());
        e
    }

    #[test]
    fn only_new_finished_lines_are_scanned() {
        let mut h = H::new(30, 5);
        let mut e = engine(vec![rule("err", "ERROR", TriggerAction::Notify)]);
        let now = Instant::now();
        h.feed("ERROR one\r\nok\r\nERROR tw");
        let s = e.scan(1, &h.t, "default", false, now);
        assert_eq!(s.fires.len(), 1, "the cursor line is not finished");
        assert_eq!(s.fires[0].matched, "ERROR");
        // Same state: nothing new.
        assert!(e.scan(1, &h.t, "default", false, now).fires.is_empty());
        h.feed("o\r\n");
        assert_eq!(e.scan(1, &h.t, "default", false, now).fires.len(), 1);
    }

    #[test]
    fn follows_scrolling_without_rescanning() {
        let mut h = H::new(20, 3);
        let mut e = engine(vec![rule("x", "line", TriggerAction::Notify)]);
        let mut total = 0;
        for i in 0..20 {
            h.feed(&format!("line {i}\r\n"));
            total += e.scan(1, &h.t, "default", false, Instant::now()).fires.len();
        }
        assert_eq!(total, 20);
    }

    #[test]
    fn highlight_marks_and_conversion() {
        let mut h = H::new(30, 4);
        let mut e = engine(vec![rule("hl", "warn+", TriggerAction::Highlight)]);
        h.feed("a warnn b\r\nnext\r\n");
        e.scan(1, &h.t, "default", false, Instant::now());
        let base = h.t.grid().scrolled_total as i64;
        let m = e.marks(1, base);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].0.start.line.0, m[0].0.start.column.0, m[0].0.end.column.0), (0, 2, 6));
        // After scrolling, the same mark follows its text.
        h.feed("1\r\n2\r\n3\r\n4\r\n");
        let base2 = h.t.grid().scrolled_total as i64;
        assert!(base2 > base);
        assert_eq!(e.marks(1, base2)[0].0.start.line.0 as i64, -(base2 - base));
    }

    #[test]
    fn capture_fires_carry_the_whole_line() {
        let mut h = H::new(40, 5);
        let mut e = engine(vec![rule("ip", "[0-9]+", TriggerAction::Capture)]);
        h.feed("host 42 is up\r\n");
        let fires = e.scan(1, &h.t, "default", false, Instant::now()).fires;
        assert_eq!(fires.len(), 1);
        assert_eq!(fires[0].matched, "42");
        assert_eq!(fires[0].line, "host 42 is up");
    }

    #[test]
    fn wrapped_line_matches_once_when_complete() {
        let mut h = H::new(5, 6);
        let mut e = engine(vec![rule("w", "defg", TriggerAction::Notify)]);
        h.feed("abcdefghij");
        assert!(e.scan(1, &h.t, "default", false, Instant::now()).fires.is_empty());
        h.feed("\r\n");
        assert_eq!(e.scan(1, &h.t, "default", false, Instant::now()).fires.len(), 1);
    }

    #[test]
    fn cooldown_and_rate_limit_and_mute() {
        let mut h = H::new(20, 40);
        let mut r = rule("n", "hit", TriggerAction::Notify);
        r.max_per_minute = 3;
        let mut e = engine(vec![r]);
        let t0 = Instant::now();
        for _ in 0..6 {
            h.feed("hit\r\n");
        }
        let s = e.scan(1, &h.t, "default", false, t0);
        assert_eq!(s.fires.len(), 3);
        assert_eq!(s.warnings.len(), 1);
        // Still muted 30 s later, released after 60 s.
        h.feed("hit\r\n");
        assert!(e.scan(1, &h.t, "default", false, t0 + Duration::from_secs(30)).fires.is_empty());
        h.feed("hit\r\n");
        assert_eq!(e.scan(1, &h.t, "default", false, t0 + Duration::from_secs(61)).fires.len(), 1);
        // Cooldown: two lines at the same time, a single action.
        let mut r2 = rule("c", "hit", TriggerAction::Bell);
        r2.cooldown_ms = 1000;
        let mut e2 = engine(vec![r2]);
        let mut h2 = H::new(20, 10);
        h2.feed("hit\r\nhit\r\n");
        assert_eq!(e2.scan(1, &h2.t, "default", false, t0).fires.len(), 1);
    }

    #[test]
    fn self_matching_send_rule_is_refused() {
        let mut r = rule("loop", "yes", TriggerAction::Send);
        r.text = Some("yes\\n".into());
        let mut e = TriggerEngine::default();
        let w = e.sync(&[r]);
        assert_eq!(w.len(), 1);
        assert!(e.rule(0).is_none());
        let mut bad = TriggerEngine::default();
        assert!(bad.sync(&[rule("b", "(", TriggerAction::Bell)])[0].contains("invalid regex"));
    }

    #[test]
    fn profile_filter_alt_screen_skip_and_toggle() {
        let mut r = rule("p", "x", TriggerAction::Notify);
        r.profile = Some("prod".into());
        let mut e = engine(vec![r]);
        let mut h = H::new(10, 4);
        h.feed("x\r\n");
        assert!(e.scan(1, &h.t, "default", false, Instant::now()).fires.is_empty());
        assert_eq!(e.scan(2, &h.t, "prod", false, Instant::now()).fires.len(), 1);
        // Alternate screen ignored.
        let mut a = H::new(10, 4);
        a.feed("\x1b[?1049hx\r\nx\r\n");
        assert!(e.scan(3, &a.t, "prod", false, Instant::now()).fires.is_empty());
        // Restored pane: what is already there is ignored.
        let mut s = H::new(10, 4);
        s.feed("x\r\nx\r\n");
        assert!(e.scan(4, &s.t, "prod", true, Instant::now()).fires.is_empty());
        s.feed("x\r\n");
        assert_eq!(e.scan(4, &s.t, "prod", true, Instant::now()).fires.len(), 1);
        e.enabled = false;
        s.feed("x\r\n");
        assert!(e.scan(4, &s.t, "prod", true, Instant::now()).fires.is_empty());
    }

    #[test]
    fn message_template_is_sanitised() {
        assert_eq!(render_message("{name}: {match}", "r", "a\u{1b}[31mb"), "r: a[31mb");
        assert_eq!(render_message(&"x".repeat(500), "r", "").chars().count(), 200);
    }
}
