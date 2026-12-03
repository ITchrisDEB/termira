//! GSUB table: header, lookup selection by feature, Coverage, and ClassDef.

use crate::error::{FontError, Result};
use crate::reader::{u16_at, Reader};

/// View of a GSUB table (no copy, no prior parsing of lookups).
#[derive(Clone, Copy)]
pub struct Gsub<'a> {
    pub t: &'a [u8],
    pub(crate) feature_list: usize,
    pub(crate) script_list: usize,
    pub(crate) lookup_list: usize,
}

/// Scripts whose default language is used to select features.
const SCRIPTS: [[u8; 4]; 2] = [*b"DFLT", *b"latn"];

impl<'a> Gsub<'a> {
    pub fn parse(t: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(t);
        let major = r.u16()?;
        r.skip(2)?;
        if major != 1 {
            return Err(FontError::Unsupported("GSUB version"));
        }
        let script_list = r.u16()? as usize;
        let feature_list = r.u16()? as usize;
        let lookup_list = r.u16()? as usize;
        u16_at(t, lookup_list)?;
        Ok(Self { t, feature_list, script_list, lookup_list })
    }

    /// Number of lookups.
    pub fn lookup_count(&self) -> u16 {
        u16_at(self.t, self.lookup_list).unwrap_or(0)
    }

    /// Absolute offset of lookup `idx`.
    pub fn lookup_offset(&self, idx: u16) -> Option<usize> {
        if idx >= self.lookup_count() {
            return None;
        }
        let o = u16_at(self.t, self.lookup_list + 2 + 2 * idx as usize).ok()?;
        Some(self.lookup_list + o as usize)
    }

    /// Lookups (sorted, deduplicated) of features `tags`, for the DFLT/latn scripts
    /// (default language) or, if those scripts are absent, for every script.
    pub fn lookups_for(&self, tags: &[[u8; 4]]) -> Vec<u16> {
        self.lookups_inner(tags).unwrap_or_default()
    }

    fn lookups_inner(&self, tags: &[[u8; 4]]) -> Result<Vec<u16>> {
        let t = self.t;
        let fl = self.feature_list;
        let fcount = u16_at(t, fl)? as usize;
        let allowed = self.script_features()?;
        let mut out: Vec<u16> = Vec::new();
        for i in 0..fcount {
            if let Some(a) = &allowed {
                if !a.contains(&(i as u16)) {
                    continue;
                }
            }
            let mut r = Reader::at(t, fl + 2 + 6 * i);
            let tag = r.bytes(4)?;
            if !tags.iter().any(|x| x == tag) {
                continue;
            }
            let fo = fl + r.u16()? as usize;
            let n = u16_at(t, fo + 2)? as usize;
            for k in 0..n {
                out.push(u16_at(t, fo + 4 + 2 * k)?);
            }
        }
        let count = self.lookup_count();
        out.retain(|&l| l < count);
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// Feature indices of the default languages of DFLT/latn; `None` = all of them.
    fn script_features(&self) -> Result<Option<Vec<u16>>> {
        let t = self.t;
        let sl = self.script_list;
        let n = u16_at(t, sl)? as usize;
        let mut found = false;
        let mut feats = Vec::new();
        for i in 0..n {
            let mut r = Reader::at(t, sl + 2 + 6 * i);
            let tag = r.bytes(4)?;
            if !SCRIPTS.iter().any(|s| s == tag) {
                continue;
            }
            let so = sl + r.u16()? as usize;
            let dl = u16_at(t, so)? as usize;
            if dl == 0 {
                continue;
            }
            let mut l = Reader::at(t, so + dl);
            l.skip(2)?;
            let req = l.u16()?;
            let cnt = l.u16()? as usize;
            found = true;
            if req != 0xFFFF {
                feats.push(req);
            }
            for _ in 0..cnt {
                feats.push(l.u16()?);
            }
        }
        Ok(found.then_some(feats))
    }
}

/// Coverage index of `gid` in the Coverage table at `off`.
pub fn coverage_index(t: &[u8], off: usize, gid: u16) -> Option<u16> {
    let mut r = Reader::at(t, off);
    let format = r.u16().ok()?;
    let count = r.u16().ok()? as usize;
    match format {
        1 => {
            let (mut lo, mut hi) = (0, count);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let g = u16_at(t, off + 4 + 2 * mid).ok()?;
                match g.cmp(&gid) {
                    std::cmp::Ordering::Equal => return Some(mid as u16),
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                }
            }
            None
        }
        2 => {
            let (mut lo, mut hi) = (0, count);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let mut e = Reader::at(t, off + 4 + 6 * mid);
                let (start, end, base) = (e.u16().ok()?, e.u16().ok()?, e.u16().ok()?);
                if gid < start {
                    hi = mid;
                } else if gid > end {
                    lo = mid + 1;
                } else {
                    return base.checked_add(gid - start);
                }
            }
            None
        }
        _ => None,
    }
}

/// Class of `gid` in the ClassDef table at `off` (0 if missing or invalid).
pub fn class_of(t: &[u8], off: usize, gid: u16) -> u16 {
    class_inner(t, off, gid).unwrap_or(0)
}

fn class_inner(t: &[u8], off: usize, gid: u16) -> Option<u16> {
    let mut r = Reader::at(t, off);
    match r.u16().ok()? {
        1 => {
            let start = r.u16().ok()?;
            let count = r.u16().ok()?;
            let i = gid.checked_sub(start)?;
            if i >= count {
                return None;
            }
            u16_at(t, off + 6 + 2 * i as usize).ok()
        }
        2 => {
            let count = r.u16().ok()? as usize;
            let (mut lo, mut hi) = (0, count);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let mut e = Reader::at(t, off + 4 + 6 * mid);
                let (start, end, class) = (e.u16().ok()?, e.u16().ok()?, e.u16().ok()?);
                if gid < start {
                    hi = mid;
                } else if gid > end {
                    lo = mid + 1;
                } else {
                    return Some(class);
                }
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_et_classes() {
        let c1 = [0, 1, 0, 3, 0, 2, 0, 5, 0, 9];
        assert_eq!(coverage_index(&c1, 0, 5), Some(1));
        assert_eq!(coverage_index(&c1, 0, 4), None);
        let c2 = [0, 2, 0, 1, 0, 10, 0, 20, 0, 4];
        assert_eq!(coverage_index(&c2, 0, 12), Some(6));
        assert_eq!(coverage_index(&c2, 0, 21), None);
        let k1 = [0, 1, 0, 5, 0, 2, 0, 7, 0, 8];
        assert_eq!(class_of(&k1, 0, 6), 8);
        assert_eq!(class_of(&k1, 0, 3), 0);
        let k2 = [0, 2, 0, 1, 0, 1, 0, 3, 0, 4];
        assert_eq!(class_of(&k2, 0, 2), 4);
        assert_eq!(coverage_index(&c1[..5], 0, 5), None);
    }

    #[test]
    fn gsub_invalide() {
        assert!(Gsub::parse(&[]).is_err());
        assert!(Gsub::parse(&[0, 2, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
        assert!(Gsub::parse(&[0, 1, 0, 0, 0, 10, 0, 10, 0, 10, 0]).is_err());
    }
}
