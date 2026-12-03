//! tmux layout string (`%layout-change`, `#{window_layout}`): `checksum,LxH,X,Y` followed by `,id` for
//! a pane, `{a,b,…}` for children side by side, `[a,b,…]` for stacked children.
//!
//! Example: `bb62,159x48,0,0{79x48,0,0,79,79x48,80,0[79x24,80,0,80,79x23,80,25,81]}` (pane 79 on the left; on the right
//! 80 above 81). The checksum is not verified: tmux recomputes it and we never send a layout back.
//! Depth and pane count are bounded: the string comes from a remote program.

use crate::ids::PaneId;

/// Maximum nesting depth accepted.
pub const MAX_DEPTH: usize = 32;
/// Maximum number of panes in a window.
pub const MAX_PANES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layout {
    Pane { id: PaneId, cols: u32, rows: u32, x: u32, y: u32 },
    /// `side_by_side`: children from left to right (`{}`); otherwise from top to bottom (`[]`).
    Split { side_by_side: bool, cols: u32, rows: u32, x: u32, y: u32, children: Vec<Layout> },
}

impl Layout {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Layout::Pane { cols, rows, .. } | Layout::Split { cols, rows, .. } => (*cols, *rows),
        }
    }

    /// Panes in reading order.
    pub fn panes(&self) -> Vec<(PaneId, u32, u32)> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<(PaneId, u32, u32)>) {
        match self {
            Layout::Pane { id, cols, rows, .. } => out.push((*id, *cols, *rows)),
            Layout::Split { children, .. } => children.iter().for_each(|c| c.collect(out)),
        }
    }
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
    panes: usize,
}

impl P<'_> {
    fn num(&mut self) -> Result<u32, String> {
        let start = self.i;
        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
            self.i += 1;
        }
        if start == self.i || self.i - start > 6 {
            return Err(format!("number expected at position {start}"));
        }
        std::str::from_utf8(&self.s[start..self.i]).ok().and_then(|t| t.parse().ok()).ok_or_else(|| "invalid number".to_string())
    }

    fn eat(&mut self, c: u8) -> Result<(), String> {
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("`{}` expected at position {}", c as char, self.i))
        }
    }

    fn cell(&mut self, depth: usize) -> Result<Layout, String> {
        if depth > MAX_DEPTH {
            return Err("layout too deeply nested".into());
        }
        let cols = self.num()?;
        self.eat(b'x')?;
        let rows = self.num()?;
        self.eat(b',')?;
        let x = self.num()?;
        self.eat(b',')?;
        let y = self.num()?;
        match self.s.get(self.i) {
            Some(b',') => {
                self.i += 1;
                let id = self.num()?;
                self.panes += 1;
                if self.panes > MAX_PANES {
                    return Err("too many panes".into());
                }
                Ok(Layout::Pane { id: PaneId(id), cols, rows, x, y })
            }
            Some(&open @ (b'{' | b'[')) => {
                self.i += 1;
                let close = if open == b'{' { b'}' } else { b']' };
                let mut children = vec![self.cell(depth + 1)?];
                while self.s.get(self.i) == Some(&b',') {
                    self.i += 1;
                    children.push(self.cell(depth + 1)?);
                }
                self.eat(close)?;
                if children.len() < 2 {
                    return Err("a container needs at least two children".into());
                }
                Ok(Layout::Split { side_by_side: open == b'{', cols, rows, x, y, children })
            }
            _ => Err(format!("`,`, `{{`, or `[` expected at position {}", self.i)),
        }
    }
}

/// Parses a layout; `Err` with the reason if it is malformed.
pub fn parse(s: &str) -> Result<Layout, String> {
    // Checksum: four hexadecimal digits, then a comma.
    let body = match s.split_once(',') {
        Some((sum, rest)) if sum.len() == 4 && sum.bytes().all(|b| b.is_ascii_hexdigit()) => rest,
        _ => return Err("checksum expected at the start".into()),
    };
    let mut p = P { s: body.as_bytes(), i: 0, panes: 0 };
    let l = p.cell(0)?;
    if p.i != body.len() {
        return Err(format!("trailing text at position {}", p.i));
    }
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_pane() {
        let l = parse("d2a0,80x24,0,0,3").unwrap();
        assert_eq!(l, Layout::Pane { id: PaneId(3), cols: 80, rows: 24, x: 0, y: 0 });
    }

    #[test]
    fn nested_splits_from_the_tmux_docs_style() {
        let l = parse("bb62,159x48,0,0{79x48,0,0,79,79x48,80,0[79x24,80,0,80,79x23,80,25,81]}").unwrap();
        let ids: Vec<u32> = l.panes().iter().map(|(p, _, _)| p.0).collect();
        assert_eq!(ids, [79, 80, 81]);
        let Layout::Split { side_by_side, children, cols, rows, .. } = &l else { panic!("split expected") };
        assert!(*side_by_side && children.len() == 2 && (*cols, *rows) == (159, 48));
        let Layout::Split { side_by_side, children, .. } = &children[1] else { panic!("nested split") };
        assert!(!*side_by_side && children.len() == 2);
    }

    #[test]
    fn three_children_in_one_container() {
        let l = parse("0000,90x10,0,0{30x10,0,0,1,29x10,31,0,2,30x10,61,0,3}").unwrap();
        assert_eq!(l.panes().len(), 3);
    }

    #[test]
    fn malformed_layouts_are_refused_without_panic() {
        for bad in ["", "d2a0", "d2a0,80x24", "d2a0,80x24,0,0", "zzzz,80x24,0,0,1", "d2a0,80x24,0,0{}", "d2a0,80x24,0,0{1x1,0,0,1}", "d2a0,80x24,0,0,1,extra", "d2a0,99999999x24,0,0,1", "d2a0,80x24,0,0{80x12,0,0,1,80x12,0,12,2"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        // too deep
        let deep = format!("d2a0,{}1x1,0,0,1{}", "1x1,0,0{".repeat(40), "}".repeat(40));
        assert!(parse(&deep).is_err());
    }
}
