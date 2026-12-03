//! Small fixed tables: head, maxp, hhea, hmtx, post, OS/2.

use crate::error::{FontError, Result};
use crate::reader::{u16_at, Reader};

/// Table `head`.
#[derive(Debug, Clone, Copy)]
pub struct Head {
    pub units_per_em: u16,
    pub mac_style: u16,
    /// 0: short `loca` offsets (u16 × 2), 1: long (u32).
    pub index_to_loc_format: i16,
}

impl Head {
    pub fn parse(t: &[u8]) -> Result<Self> {
        let mut r = Reader::at(t, 18);
        let units_per_em = r.u16()?;
        if !(16..=16384).contains(&units_per_em) {
            return Err(FontError::Invalid("unitsPerEm"));
        }
        let mac_style = Reader::at(t, 44).u16()?;
        let index_to_loc_format = Reader::at(t, 50).i16()?;
        if !(0..=1).contains(&index_to_loc_format) {
            return Err(FontError::Invalid("indexToLocFormat"));
        }
        Ok(Self { units_per_em, mac_style, index_to_loc_format })
    }
}

/// Number of glyphs (`maxp`).
pub fn parse_maxp(t: &[u8]) -> Result<u16> {
    let n = u16_at(t, 4)?;
    if n == 0 {
        return Err(FontError::Invalid("numGlyphs is zero"));
    }
    Ok(n)
}

/// Table `hhea`.
#[derive(Debug, Clone, Copy)]
pub struct Hhea {
    pub ascent: i16,
    pub descent: i16,
    pub line_gap: i16,
    pub num_h_metrics: u16,
}

impl Hhea {
    pub fn parse(t: &[u8]) -> Result<Self> {
        let mut r = Reader::at(t, 4);
        let ascent = r.i16()?;
        let descent = r.i16()?;
        let line_gap = r.i16()?;
        let num_h_metrics = Reader::at(t, 34).u16()?;
        Ok(Self { ascent, descent, line_gap, num_h_metrics })
    }
}

/// Advance (in font units) of glyph `gid` in `hmtx`.
pub fn advance(hmtx: &[u8], num_h_metrics: u16, gid: u16) -> Result<u16> {
    if num_h_metrics == 0 {
        return Err(FontError::Invalid("numberOfHMetrics is zero"));
    }
    let i = gid.min(num_h_metrics - 1) as usize;
    u16_at(hmtx, i * 4)
}

/// Useful information from `post`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Post {
    pub underline_position: i16,
    pub underline_thickness: i16,
    pub is_fixed_pitch: bool,
}

impl Post {
    pub fn parse(t: &[u8]) -> Result<Self> {
        let mut r = Reader::at(t, 8);
        let underline_position = r.i16()?;
        let underline_thickness = r.i16()?;
        let is_fixed_pitch = r.u32()? != 0;
        Ok(Self { underline_position, underline_thickness, is_fixed_pitch })
    }
}

/// Useful information from `OS/2`.
#[derive(Debug, Clone, Copy)]
pub struct Os2 {
    pub weight: u16,
    pub italic: bool,
    pub typo_ascender: Option<i16>,
    pub typo_descender: Option<i16>,
}

impl Os2 {
    pub fn parse(t: &[u8]) -> Result<Self> {
        let weight = u16_at(t, 4)?;
        let sel = u16_at(t, 62)?;
        let typo_ascender = Reader::at(t, 68).i16().ok();
        let typo_descender = Reader::at(t, 70).i16().ok();
        Ok(Self { weight, italic: sel & 1 != 0, typo_ascender, typo_descender })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_tronquees() {
        assert!(Head::parse(&[0; 10]).is_err());
        assert!(Head::parse(&[0; 54]).is_err()); // unitsPerEm = 0
        assert!(parse_maxp(&[0; 3]).is_err());
        assert!(Hhea::parse(&[0; 20]).is_err());
        assert!(advance(&[], 0, 0).is_err());
        assert!(advance(&[0], 1, 5).is_err());
        assert!(Post::parse(&[0; 5]).is_err());
        assert!(Os2::parse(&[0; 40]).is_err());
    }
}
