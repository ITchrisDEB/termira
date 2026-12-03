//! UAX #9 bidirectional algorithm: level resolution (rules P2-P3, X1-X10, W1-W7, N0-N2, I1-I2).
//!
//! The supplied text is treated as ONE paragraph (one terminal line): a paragraph
//! separator (B) stays in the line at the base level. Visual reordering (L1, L2) is
//! in [`crate::bidi_reorder`].

use crate::bidi_class::{bidi_class, bracket, BidiClass as C, Bracket, Level};

/// Base direction of the paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BaseDirection {
    /// Determined by the first strong character (rules P2-P3), left-to-right by default.
    #[default]
    Auto,
    Ltr,
    Rtl,
}

/// Index of the matching PDI (BD9) for each isolate initiator.
fn matching_pdi(classes: &[C]) -> Vec<Option<usize>> {
    let mut m = vec![None; classes.len()];
    let mut stack = Vec::new();
    for (i, &c) in classes.iter().enumerate() {
        if c.is_isolate_initiator() {
            stack.push(i);
        } else if c == C::PDI {
            if let Some(open) = stack.pop() {
                m[open] = Some(i);
            }
        }
    }
    m
}

/// First strong character of `range`, skipping isolates (P2): `Some(1)` for R/AL, `Some(0)` for L.
fn first_strong(classes: &[C], pdi: &[Option<usize>], from: usize, to: usize) -> Option<u8> {
    let mut i = from;
    while i < to {
        match classes[i] {
            C::L => return Some(0),
            C::R | C::AL => return Some(1),
            c if c.is_isolate_initiator() => i = pdi[i]?,
            _ => {}
        }
        i += 1;
    }
    None
}

#[derive(Clone, Copy)]
struct Status {
    level: u8,
    over: Option<C>,
    isolate: bool,
}

/// Rules X1 through X8: explicit levels and classes after overrides (LRO/RLO).
fn explicit(classes: &[C], pdi: &[Option<usize>], para: u8) -> (Vec<u8>, Vec<C>) {
    let max = Level::MAX_DEPTH;
    let mut levels = vec![para; classes.len()];
    let mut res = classes.to_vec();
    let mut stack = vec![Status {
        level: para,
        over: None,
        isolate: false,
    }];
    let (mut ov_iso, mut ov_emb, mut valid_iso) = (0usize, 0usize, 0usize);
    for (i, &c) in classes.iter().enumerate() {
        let top = *stack.last().unwrap();
        match c {
            C::RLE | C::LRE | C::RLO | C::LRO => {
                levels[i] = top.level;
                let rtl = matches!(c, C::RLE | C::RLO);
                let new = if rtl {
                    (top.level + 1) | 1
                } else {
                    (top.level + 2) & !1
                };
                if new <= max && ov_iso == 0 && ov_emb == 0 {
                    let over = match c {
                        C::RLO => Some(C::R),
                        C::LRO => Some(C::L),
                        _ => None,
                    };
                    stack.push(Status {
                        level: new,
                        over,
                        isolate: false,
                    });
                } else if ov_iso == 0 {
                    ov_emb += 1;
                }
            }
            C::RLI | C::LRI | C::FSI => {
                levels[i] = top.level;
                if let Some(o) = top.over {
                    res[i] = o;
                }
                let rtl = match c {
                    C::RLI => true,
                    C::LRI => false,
                    _ => {
                        first_strong(classes, pdi, i + 1, pdi[i].unwrap_or(classes.len()))
                            == Some(1)
                    }
                };
                let new = if rtl {
                    (top.level + 1) | 1
                } else {
                    (top.level + 2) & !1
                };
                if new <= max && ov_iso == 0 && ov_emb == 0 {
                    valid_iso += 1;
                    stack.push(Status {
                        level: new,
                        over: None,
                        isolate: true,
                    });
                } else {
                    ov_iso += 1;
                }
            }
            C::PDI => {
                if ov_iso > 0 {
                    ov_iso -= 1;
                } else if valid_iso > 0 {
                    ov_emb = 0;
                    while !stack.last().unwrap().isolate {
                        stack.pop();
                    }
                    stack.pop();
                    valid_iso -= 1;
                }
                let top = *stack.last().unwrap();
                levels[i] = top.level;
                if let Some(o) = top.over {
                    res[i] = o;
                }
            }
            C::PDF => {
                levels[i] = top.level;
                if ov_iso > 0 {
                } else if ov_emb > 0 {
                    ov_emb -= 1;
                } else if !top.isolate && stack.len() >= 2 {
                    stack.pop();
                }
            }
            C::B => levels[i] = para,
            C::BN => levels[i] = top.level,
            _ => {
                levels[i] = top.level;
                if let Some(o) = top.over {
                    res[i] = o;
                }
            }
        }
    }
    (levels, res)
}

/// Isolating run sequence (BD13): character indices, sos, and eos.
struct Sequence {
    idx: Vec<usize>,
    sos: C,
    eos: C,
}

fn dir_of(level: u8) -> C {
    if level % 2 == 1 {
        C::R
    } else {
        C::L
    }
}

/// X9 + X10: builds the isolating run sequences over the characters that were not removed.
fn sequences(orig: &[C], levels: &[u8], pdi: &[Option<usize>], para: u8) -> Vec<Sequence> {
    let kept: Vec<usize> = (0..orig.len())
        .filter(|&i| !orig[i].is_removed_by_x9())
        .collect();
    // Level runs (over the characters that were kept).
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for &i in &kept {
        match runs.last_mut() {
            Some(r) if levels[*r.last().unwrap()] == levels[i] => r.push(i),
            _ => runs.push(vec![i]),
        }
    }
    let mut run_starting_at = vec![usize::MAX; orig.len()];
    for (k, r) in runs.iter().enumerate() {
        run_starting_at[r[0]] = k;
    }
    let mut open_of = vec![None; orig.len()];
    for (open, p) in pdi.iter().enumerate() {
        if let Some(p) = p {
            open_of[*p] = Some(open);
        }
    }
    let pos_in_kept: Vec<usize> = {
        let mut v = vec![usize::MAX; orig.len()];
        for (k, &i) in kept.iter().enumerate() {
            v[i] = k;
        }
        v
    };
    // A PDI at the start of a run extends its initiator's sequence if that initiator ended its run.
    let continues = |first: usize| {
        open_of[first].is_some_and(|open| {
            pos_in_kept[open] != usize::MAX
                && kept
                    .get(pos_in_kept[open] + 1)
                    .is_some_and(|&n| levels[n] != levels[open])
        })
    };
    let mut out = Vec::new();
    for r in &runs {
        if continues(r[0]) {
            continue;
        }
        let mut idx = r.clone();
        loop {
            let last = *idx.last().unwrap();
            let Some(p) = orig[last]
                .is_isolate_initiator()
                .then(|| pdi[last])
                .flatten()
            else {
                break;
            };
            let k = run_starting_at[p];
            if k == usize::MAX {
                break;
            }
            idx.extend_from_slice(&runs[k]);
        }
        let first = idx[0];
        let last = *idx.last().unwrap();
        let level = levels[first];
        let before = match pos_in_kept[first] {
            0 => para,
            k => levels[kept[k - 1]],
        };
        let after = if orig[last].is_isolate_initiator() && pdi[last].is_none() {
            para
        } else {
            match kept.get(pos_in_kept[last] + 1) {
                Some(&n) => levels[n],
                None => para,
            }
        };
        out.push(Sequence {
            sos: dir_of(level.max(before)),
            eos: dir_of(level.max(after)),
            idx,
        });
    }
    out
}

/// Rules W1 through W7 on a sequence.
fn weak(cls: &mut [C], sos: C) {
    let n = cls.len();
    // W1
    for i in 0..n {
        if cls[i] == C::NSM {
            cls[i] = match i.checked_sub(1).map(|j| cls[j]) {
                None => sos,
                Some(p) if p.is_isolate_initiator() || p == C::PDI => C::ON,
                Some(p) => p,
            };
        }
    }
    // W2 and W3
    let mut last_strong = sos;
    for c in cls.iter_mut() {
        match *c {
            C::L | C::R | C::AL => last_strong = *c,
            C::EN if last_strong == C::AL => *c = C::AN,
            _ => {}
        }
    }
    for c in cls.iter_mut() {
        if *c == C::AL {
            *c = C::R;
        }
    }
    // W4
    for i in 1..n.saturating_sub(1) {
        let (p, c, nx) = (cls[i - 1], cls[i], cls[i + 1]);
        if c == C::ES && p == C::EN && nx == C::EN {
            cls[i] = C::EN;
        } else if c == C::CS && p == nx && (p == C::EN || p == C::AN) {
            cls[i] = p;
        }
    }
    // W5
    let mut i = 0;
    while i < n {
        if cls[i] == C::ET {
            let mut j = i;
            while j < n && cls[j] == C::ET {
                j += 1;
            }
            if (i > 0 && cls[i - 1] == C::EN) || (j < n && cls[j] == C::EN) {
                cls[i..j].fill(C::EN);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // W6 and W7
    let mut last_strong = sos;
    for c in cls.iter_mut() {
        if matches!(*c, C::ES | C::ET | C::CS) {
            *c = C::ON;
        }
        match *c {
            C::L | C::R => last_strong = *c,
            C::EN if last_strong == C::L => *c = C::L,
            _ => {}
        }
    }
}

/// “Strong” direction for N0-N2: EN and AN count as R.
fn strong(c: C) -> Option<C> {
    match c {
        C::L => Some(C::L),
        C::R | C::EN | C::AN => Some(C::R),
        _ => None,
    }
}

/// N0: bracket pairs (BD16).
fn brackets(cls: &mut [C], text: &[char], orig: &[C], seq: &Sequence, level: u8) {
    let n = seq.idx.len();
    let mut stack: Vec<(u32, usize)> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for k in 0..n {
        if cls[k] != C::ON {
            continue;
        }
        let Some((id, kind)) = bracket(text[seq.idx[k]]) else {
            continue;
        };
        match kind {
            Bracket::Open => {
                if stack.len() == 63 {
                    break;
                }
                stack.push((id, k));
            }
            Bracket::Close => {
                if let Some(p) = stack.iter().rposition(|&(o, _)| o == id) {
                    pairs.push((stack[p].1, k));
                    stack.truncate(p);
                }
            }
        }
    }
    pairs.sort_unstable();
    let e = dir_of(level);
    for (open, close) in pairs {
        let (mut found_e, mut found_o) = (false, false);
        for &c in &cls[open + 1..close] {
            match strong(c) {
                Some(d) if d == e => found_e = true,
                Some(_) => found_o = true,
                None => {}
            }
        }
        let new = if found_e {
            e
        } else if found_o {
            let ctx = cls[..open]
                .iter()
                .rev()
                .find_map(|&c| strong(c))
                .unwrap_or(seq.sos);
            if ctx != e {
                ctx
            } else {
                e
            }
        } else {
            continue;
        };
        for pos in [open, close] {
            cls[pos] = new;
            let mut j = pos + 1;
            while j < n && orig[seq.idx[j]] == C::NSM {
                cls[j] = new;
                j += 1;
            }
        }
    }
}

/// N1 and N2: neutrals between two identical directions, otherwise the embedding direction.
fn neutrals(cls: &mut [C], sos: C, eos: C, level: u8) {
    let n = cls.len();
    let mut i = 0;
    while i < n {
        if !cls[i].is_neutral_or_isolate() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < n && cls[j].is_neutral_or_isolate() {
            j += 1;
        }
        let before = if i == 0 {
            sos
        } else {
            strong(cls[i - 1]).unwrap_or(C::L)
        };
        let after = if j == n {
            eos
        } else {
            strong(cls[j]).unwrap_or(C::L)
        };
        cls[i..j].fill(if before == after {
            before
        } else {
            dir_of(level)
        });
        i = j;
    }
}

/// Resolved levels (one per character) and the base level of a line, rules P2-I2.
///
/// Characters removed by X9 (embedding codes, BN) receive the level of the previous character.
pub fn resolve_levels(text: &str, base: BaseDirection) -> (Vec<Level>, Level) {
    let chars: Vec<char> = text.chars().collect();
    let orig: Vec<C> = chars.iter().map(|&c| bidi_class(c)).collect();
    let pdi = matching_pdi(&orig);
    let para = match base {
        BaseDirection::Ltr => 0,
        BaseDirection::Rtl => 1,
        BaseDirection::Auto => first_strong(&orig, &pdi, 0, orig.len()).unwrap_or(0),
    };
    let (mut levels, res) = explicit(&orig, &pdi, para);
    for seq in sequences(&orig, &levels, &pdi, para) {
        let level = levels[seq.idx[0]];
        let mut cls: Vec<C> = seq.idx.iter().map(|&i| res[i]).collect();
        weak(&mut cls, seq.sos);
        brackets(&mut cls, &chars, &orig, &seq, level);
        neutrals(&mut cls, seq.sos, seq.eos, level);
        for (k, &i) in seq.idx.iter().enumerate() {
            levels[i] = match (level % 2, cls[k]) {
                (0, C::R) => level + 1,
                (0, C::AN | C::EN) => level + 2,
                (1, C::L | C::EN | C::AN) => level + 1,
                _ => level,
            };
        }
    }
    // Removed characters: level of the previous one (or the base level).
    let mut prev = para;
    for i in 0..orig.len() {
        if orig[i].is_removed_by_x9() {
            levels[i] = prev;
        } else {
            prev = levels[i];
        }
    }
    (levels.into_iter().map(Level).collect(), Level(para))
}
