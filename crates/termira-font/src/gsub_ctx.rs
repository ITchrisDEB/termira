//! Contextual GSUB lookups: type 5 (context) and type 6 (chained context), formats 1, 2, and 3.
//! These carry the `calt` ligatures of JetBrains Mono and Fira Code.

use crate::gsub::{class_of, coverage_index, Gsub};
use crate::gsub_apply::{apply_at, GlyphInfo};
use crate::reader::{u16_at, Reader};

/// Sequence of `n` `u16` values at offset `off`.
#[derive(Clone, Copy, Default)]
struct Seq {
    off: usize,
    n: usize,
}

/// How to compare a sequence value to a glyph.
#[derive(Clone, Copy)]
enum Test {
    Glyph,
    Class(usize),
    /// Value = Coverage offset relative to `base`.
    Cov(usize),
}

impl Test {
    fn check(self, t: &[u8], val: u16, gid: u16) -> bool {
        match self {
            Test::Glyph => val == gid,
            Test::Class(cd) => class_of(t, cd, gid) == val,
            Test::Cov(base) => coverage_index(t, base + val as usize, gid).is_some(),
        }
    }
}

/// Decoded rule (simple context: `bt` and `la` empty).
struct Rule {
    bt: Seq,
    input: Seq,
    /// The first input glyph is already validated (formats 1 and 2) and absent from `input`.
    skip_first: bool,
    in_total: usize,
    la: Seq,
    recs: Seq,
}

/// Applies a type 5 or 6 lookup whose subtable is at `st`.
pub fn apply_context(
    g: &Gsub,
    kind: u16,
    st: usize,
    buf: &mut Vec<GlyphInfo>,
    pos: usize,
    depth: u32,
) -> Option<usize> {
    let t = g.t;
    let format = u16_at(t, st).ok()?;
    let chain = kind == 6;
    let gid = buf[pos].glyph;
    match format {
        1 | 2 => {
            let cov = st + u16_at(t, st + 2).ok()? as usize;
            coverage_index(t, cov, gid)?;
            // Disposition : fmt1 [fmt, cov, count, sets[]] ; fmt2 5 : [fmt, cov, classDef, count, sets[]],
            // fmt2 6 : [fmt, cov, btCD, inCD, laCD, count, sets[]].
            let (tests, sets_at, set_idx) = if format == 1 {
                ([Test::Glyph; 3], st + 4, coverage_index(t, cov, gid)? as usize)
            } else if chain {
                let cd = |i: usize| st + u16_at(t, st + 4 + 2 * i).unwrap_or(0) as usize;
                let tests = [Test::Class(cd(0)), Test::Class(cd(1)), Test::Class(cd(2))];
                (tests, st + 10, class_of(t, cd(1), gid) as usize)
            } else {
                let cd = st + u16_at(t, st + 4).ok()? as usize;
                ([Test::Class(cd); 3], st + 6, class_of(t, cd, gid) as usize)
            };
            let count = u16_at(t, sets_at).ok()? as usize;
            if set_idx >= count {
                return None;
            }
            let so = u16_at(t, sets_at + 2 + 2 * set_idx).ok()? as usize;
            if so == 0 {
                return None;
            }
            let set = st + so;
            let rc = u16_at(t, set).ok()? as usize;
            for i in 0..rc {
                let ro = set + u16_at(t, set + 2 + 2 * i).ok()? as usize;
                let Some(rule) = decode_rule(t, ro, chain, true) else { continue };
                if let Some(n) = try_rule(g, &rule, tests, buf, pos, depth) {
                    return Some(n);
                }
            }
            None
        }
        3 => {
            let rule = decode_rule(t, st + 2, chain, false)?;
            let tests = [Test::Cov(st); 3];
            // Format 3: the coverage of the first glyph is part of `input`.
            try_rule(g, &rule, tests, buf, pos, depth)
        }
        _ => None,
    }
}

/// Decodes a rule. `elide_first`: formats 1/2 (first input glyph not stored).
/// For format 3 (`elide_first` false), `off` points just after the format field.
fn decode_rule(t: &[u8], off: usize, chain: bool, elide_first: bool) -> Option<Rule> {
    let mut o = off;
    let seq = |o: &mut usize, elide: usize| -> Option<(Seq, usize)> {
        let total = u16_at(t, *o).ok()? as usize;
        let n = total.saturating_sub(elide);
        let s = Seq { off: *o + 2, n };
        *o += 2 + 2 * n;
        Some((s, total))
    };
    if chain {
        let (bt, _) = seq(&mut o, 0)?;
        let (input, total) = seq(&mut o, usize::from(elide_first))?;
        let (la, _) = seq(&mut o, 0)?;
        let rn = u16_at(t, o).ok()? as usize;
        Some(Rule { bt, input, skip_first: elide_first, in_total: total, la, recs: Seq { off: o + 2, n: rn } })
    } else if elide_first {
        // Simple context rule: glyphCount, substCount, input[glyphCount - 1], records.
        let total = u16_at(t, o).ok()? as usize;
        let rn = u16_at(t, o + 2).ok()? as usize;
        let input = Seq { off: o + 4, n: total.saturating_sub(1) };
        let recs = Seq { off: o + 4 + 2 * input.n, n: rn };
        Some(Rule { bt: Seq::default(), input, skip_first: true, in_total: total, la: Seq::default(), recs })
    } else {
        // Type 5 format 3: glyphCount, substCount, coverages[glyphCount], records.
        let total = u16_at(t, o).ok()? as usize;
        let rn = u16_at(t, o + 2).ok()? as usize;
        let input = Seq { off: o + 4, n: total };
        let recs = Seq { off: o + 4 + 2 * total, n: rn };
        Some(Rule { bt: Seq::default(), input, skip_first: false, in_total: total, la: Seq::default(), recs })
    }
}

/// Tests a rule at `pos`, then applies its nested lookups.
fn try_rule(
    g: &Gsub,
    rule: &Rule,
    tests: [Test; 3],
    buf: &mut Vec<GlyphInfo>,
    pos: usize,
    depth: u32,
) -> Option<usize> {
    let t = g.t;
    if rule.in_total == 0 || pos + rule.in_total > buf.len() {
        return None;
    }
    let first = usize::from(rule.skip_first);
    for i in 0..rule.input.n {
        let v = u16_at(t, rule.input.off + 2 * i).ok()?;
        if !tests[1].check(t, v, buf[pos + first + i].glyph) {
            return None;
        }
    }
    for i in 0..rule.bt.n {
        let v = u16_at(t, rule.bt.off + 2 * i).ok()?;
        let p = pos.checked_sub(1 + i)?;
        if !tests[0].check(t, v, buf[p].glyph) {
            return None;
        }
    }
    for i in 0..rule.la.n {
        let v = u16_at(t, rule.la.off + 2 * i).ok()?;
        let b = buf.get(pos + rule.in_total + i)?;
        if !tests[2].check(t, v, b.glyph) {
            return None;
        }
    }
    // Nested lookups; the accumulated offset follows ligatures that shorten the buffer.
    let mut delta: isize = 0;
    let mut r = Reader::at(t, rule.recs.off);
    for _ in 0..rule.recs.n {
        let (Ok(seq_idx), Ok(lookup)) = (r.u16(), r.u16()) else { break };
        let Some(p) = (pos + seq_idx as usize).checked_add_signed(delta) else { continue };
        let before = buf.len() as isize;
        let _ = apply_at(g, lookup, buf, p, depth + 1);
        delta += buf.len() as isize - before;
    }
    Some((rule.in_total as isize + delta).max(1) as usize)
}
