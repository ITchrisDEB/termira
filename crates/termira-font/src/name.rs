//! `name` table: family, subfamily, full name, PostScript name.

use crate::error::Result;
use crate::reader::Reader;

/// Names of a font (empty strings when absent).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    pub family: String,
    pub subfamily: String,
    pub full_name: String,
    pub postscript_name: String,
}

/// Maximum number of records examined.
const MAX_RECORDS: u16 = 4096;

impl Names {
    /// Parses `name`; prefers IDs 16/17 (typographic family/subfamily) over IDs 1/2.
    pub fn parse(t: &[u8]) -> Result<Self> {
        let mut r = Reader::new(t);
        r.skip(2)?;
        let count = r.u16()?.min(MAX_RECORDS);
        let storage = r.u16()? as usize;
        let mut best: [(u8, String); 7] = Default::default();
        for _ in 0..count {
            let platform = r.u16()?;
            let encoding = r.u16()?;
            let lang = r.u16()?;
            let id = r.u16()?;
            let len = r.u16()? as usize;
            let off = r.u16()? as usize;
            if !matches!(id, 1 | 2 | 4 | 6 | 16 | 17) {
                continue;
            }
            let Some(raw) = storage
                .checked_add(off)
                .and_then(|s| t.get(s..s.checked_add(len)?))
            else {
                continue;
            };
            let unicode = platform == 0 || (platform == 3 && matches!(encoding, 0 | 1 | 10));
            // Priority: English Windows > Unicode > Mac Roman.
            let prio = match (platform, lang) {
                (3, 0x409) => 3,
                _ if unicode => 2,
                (1, 0) => 1,
                _ => 0,
            };
            if prio == 0 {
                continue;
            }
            let text = if unicode { utf16be(raw) } else { raw.iter().map(|&b| b as char).collect() };
            let slot = match id {
                1 => 0,
                2 => 1,
                4 => 2,
                6 => 3,
                16 => 5,
                _ => 6,
            };
            if prio > best[slot].0 {
                best[slot] = (prio, text);
            }
        }
        let pick = |typo: usize, plain: usize| {
            if best[typo].1.is_empty() { best[plain].1.clone() } else { best[typo].1.clone() }
        };
        Ok(Self {
            family: pick(5, 0),
            subfamily: pick(6, 1),
            full_name: best[2].1.clone(),
            postscript_name: best[3].1.clone(),
        })
    }
}

fn utf16be(raw: &[u8]) -> String {
    let units = raw.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]]));
    char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(records: &[(u16, u16, u16, u16, &[u8])]) -> Vec<u8> {
        let mut t = vec![0, 0];
        t.extend((records.len() as u16).to_be_bytes());
        t.extend((6 + 12 * records.len() as u16).to_be_bytes());
        let mut strings = Vec::new();
        for &(p, e, l, id, s) in records {
            for v in [p, e, l, id, s.len() as u16, strings.len() as u16] {
                t.extend(v.to_be_bytes());
            }
            strings.extend_from_slice(s);
        }
        t.extend(strings);
        t
    }

    #[test]
    fn decode_utf16_et_mac() {
        let t = build(&[
            (3, 1, 0x409, 1, &[0, b'A', 0, b'b']),
            (1, 0, 0, 1, b"Mac"),
            (3, 1, 0x409, 2, &[0, b'R']),
            (3, 1, 0x409, 16, &[0, b'T', 0, b'y']),
        ]);
        let n = Names::parse(&t).unwrap();
        assert_eq!(n.family, "Ty");
        assert_eq!(n.subfamily, "R");
        for k in 0..t.len() {
            let _ = Names::parse(&t[..k]);
        }
    }
}
