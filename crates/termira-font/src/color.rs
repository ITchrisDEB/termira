//! Color bitmaps `CBLC` / `CBDT` (Noto Color Emoji glyphs) and `sbix` (Apple Color Emoji): no outline is rendered, the glyph PNG
//! is recovered.
//! Supported formats: index subtables 1, 2, and 3; images 17 (small metrics), 18 (big metrics), and 19 (metrics in the index).
//! `sbix`: PNG images (`dupe` references followed once), the largest strike that has the glyph.
//! Code specific to termira (MIT), based on the OpenType specification (CBLC/CBDT, sbix).

use crate::error::{FontError, Result};
use crate::reader::{u16_at, u32_at, Reader};

/// PNG of a glyph with its metrics (pixels of the font layout, `ppem` per line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorGlyph<'a> {
    pub png: &'a [u8],
    /// Font size this bitmap was drawn for.
    pub ppem: u8,
    pub width: u8,
    pub height: u8,
    pub bearing_x: i8,
    pub bearing_y: i8,
    pub advance: u8,
}

/// Looks up the bitmap of glyph `gid` in the largest offered size (`cblc` and `cbdt` are the whole tables).
pub fn find<'a>(cblc: &[u8], cbdt: &'a [u8], gid: u16) -> Result<Option<ColorGlyph<'a>>> {
    let n_sizes = u32_at(cblc, 4)? as usize;
    if n_sizes > 64 {
        return Err(FontError::Unsupported("too many CBLC sizes"));
    }
    // Largest size that covers the glyph.
    let mut best: Option<(u8, usize)> = None;
    for i in 0..n_sizes {
        let rec = 8 + i * 48;
        let (first, last) = (u16_at(cblc, rec + 40)?, u16_at(cblc, rec + 42)?);
        let ppem = *cblc.get(rec + 44).ok_or(FontError::Truncated("CBLC"))?;
        if gid >= first && gid <= last && best.is_none_or(|(p, _)| ppem > p) {
            best = Some((ppem, rec));
        }
    }
    let Some((ppem, rec)) = best else { return Ok(None) };
    let array = u32_at(cblc, rec)? as usize;
    let n_sub = u32_at(cblc, rec + 8)? as usize;
    for k in 0..n_sub.min(65_536) {
        let e = array + k * 8;
        let (first, last, add) = (u16_at(cblc, e)?, u16_at(cblc, e + 2)?, u32_at(cblc, e + 4)? as usize);
        if gid < first || gid > last {
            continue;
        }
        let sub = array + add;
        let (index_format, image_format, data_off) = (u16_at(cblc, sub)?, u16_at(cblc, sub + 2)?, u32_at(cblc, sub + 4)? as usize);
        let i = (gid - first) as usize;
        let (start, len) = match index_format {
            1 => {
                let (a, b) = (u32_at(cblc, sub + 8 + i * 4)? as usize, u32_at(cblc, sub + 8 + (i + 1) * 4)? as usize);
                (a, b.saturating_sub(a))
            }
            2 => {
                let size = u32_at(cblc, sub + 8)? as usize;
                (size * i, size)
            }
            3 => {
                let (a, b) = (u16_at(cblc, sub + 8 + i * 2)? as usize, u16_at(cblc, sub + 8 + (i + 1) * 2)? as usize);
                (a, b.saturating_sub(a))
            }
            _ => return Ok(None),
        };
        if len == 0 {
            return Ok(None);
        }
        let at = data_off.checked_add(start).ok_or(FontError::Truncated("CBDT"))?;
        let slice = cbdt.get(at..at.checked_add(len).ok_or(FontError::Truncated("CBDT"))?).ok_or(FontError::Truncated("CBDT"))?;
        let mut r = Reader::new(slice);
        let (h, w, bx, by, adv) = match image_format {
            17 => {
                let (h, w, bx, by, adv) = (r.u8()?, r.u8()?, r.i8()?, r.i8()?, r.u8()?);
                (h, w, bx, by, adv)
            }
            18 => {
                let (h, w, bx, by, adv) = (r.u8()?, r.u8()?, r.i8()?, r.i8()?, r.u8()?);
                r.skip(3)?; // vertBearingX, vertBearingY, vertAdvance
                (h, w, bx, by, adv)
            }
            19 => {
                // Metrics in index subtable 2: after the 8-byte header and `imageSize`.
                let m = if index_format == 2 { sub + 12 } else { return Ok(None) };
                let (h, w) = (*cblc.get(m).unwrap_or(&0), *cblc.get(m + 1).unwrap_or(&0));
                let (bx, by, adv) = (*cblc.get(m + 2).unwrap_or(&0) as i8, *cblc.get(m + 3).unwrap_or(&0) as i8, *cblc.get(m + 4).unwrap_or(&0));
                (h, w, bx, by, adv)
            }
            _ => return Ok(None),
        };
        let n = r.u32()? as usize;
        let png = r.bytes(n)?;
        return Ok(Some(ColorGlyph { png, ppem, width: w, height: h, bearing_x: bx, bearing_y: by, advance: adv }));
    }
    Ok(None)
}

/// Looks up the PNG of glyph `gid` in an `sbix` table (`num_glyphs` from `maxp`), in the largest strike that has it.
pub fn find_sbix(sbix: &[u8], num_glyphs: u16, gid: u16) -> Result<Option<ColorGlyph<'_>>> {
    if gid >= num_glyphs {
        return Ok(None);
    }
    let n_strikes = u32_at(sbix, 4)? as usize;
    if n_strikes > 64 {
        return Err(FontError::Unsupported("too many sbix strikes"));
    }
    // Glyph data of `g` in the strike at `st`: originOffsetX, originOffsetY, graphicType, data.
    let record = |st: usize, g: u16| -> Result<&[u8]> {
        let at = st + 4 + g as usize * 4;
        let (a, b) = (u32_at(sbix, at)? as usize, u32_at(sbix, at + 4)? as usize);
        if b <= a {
            return Ok(&[]);
        }
        sbix.get(st + a..st + b).ok_or(FontError::Truncated("sbix"))
    };
    let mut best: Option<(u16, usize)> = None;
    for i in 0..n_strikes {
        let st = u32_at(sbix, 8 + i * 4)? as usize;
        let ppem = u16_at(sbix, st)?;
        if record(st, gid)?.len() > 8 && best.is_none_or(|(p, _)| ppem > p) {
            best = Some((ppem, st));
        }
    }
    let Some((ppem, st)) = best else { return Ok(None) };
    let mut rec = record(st, gid)?;
    if rec.get(4..8) == Some(b"dupe") {
        let target = u16_at(rec, 8)?;
        if target >= num_glyphs {
            return Ok(None);
        }
        rec = record(st, target)?;
    }
    if rec.len() <= 8 || rec.get(4..8) != Some(b"png ") {
        return Ok(None);
    }
    let (bx, by) = (u16_at(rec, 0)? as i16, u16_at(rec, 2)? as i16);
    let png = &rec[8..];
    // Image size from the PNG header (IHDR), for the metrics only.
    let dim = |o: usize| png.get(o..o + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]).min(255) as u8);
    let clamp = |v: i16| v.clamp(i8::MIN as i16, i8::MAX as i16) as i8;
    Ok(Some(ColorGlyph { png, ppem: ppem.min(255) as u8, width: dim(16), height: dim(20), bearing_x: clamp(bx), bearing_y: clamp(by), advance: ppem.min(255) as u8 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal sbix: 3 glyphs, two strikes (20 and 40 ppem); glyph 1 is a PNG in both, glyph 2 a `dupe` of 1 in the 40 strike only.
    fn sbix_table() -> Vec<u8> {
        let png20 = [0x89, b'P', b'N', b'G', 20];
        let png40 = [0x89, b'P', b'N', b'G', 40];
        let strike = |ppem: u16, glyphs: &[&[u8]]| {
            let mut s: Vec<u8> = Vec::new();
            s.extend(ppem.to_be_bytes());
            s.extend(72u16.to_be_bytes());
            let mut off = 4 + (glyphs.len() as u32 + 1) * 4;
            let mut data: Vec<u8> = Vec::new();
            for g in glyphs {
                s.extend(off.to_be_bytes());
                off += g.len() as u32;
                data.extend(*g);
            }
            s.extend(off.to_be_bytes());
            s.extend(data);
            s
        };
        let rec = |tag: &[u8; 4], body: &[u8]| [&[0u8, 1, 0, 2][..], tag, body].concat();
        let s20 = strike(20, &[&[], &rec(b"png ", &png20), &[]]);
        let s40 = strike(40, &[&[], &rec(b"png ", &png40), &rec(b"dupe", &1u16.to_be_bytes())]);
        let mut t: Vec<u8> = vec![0, 1, 0, 1];
        t.extend(2u32.to_be_bytes());
        let first = 16u32;
        t.extend(first.to_be_bytes());
        t.extend((first + s20.len() as u32).to_be_bytes());
        t.extend(s20);
        t.extend(s40);
        t
    }

    #[test]
    fn sbix_plus_grande_taille_et_dupe() {
        let t = sbix_table();
        let g = find_sbix(&t, 3, 1).unwrap().unwrap();
        assert_eq!((g.ppem, g.png, g.bearing_x, g.bearing_y), (40, &[0x89, b'P', b'N', b'G', 40][..], 1, 2));
        assert_eq!(find_sbix(&t, 3, 2).unwrap().unwrap().png, &[0x89, b'P', b'N', b'G', 40]);
        assert_eq!(find_sbix(&t, 3, 0).unwrap(), None);
        assert_eq!(find_sbix(&t, 3, 7).unwrap(), None);
    }

    /// Minimal CBLC/CBDT: one size, one glyph (7), format-1 index, format-17 image.
    fn tables() -> (Vec<u8>, Vec<u8>) {
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        let mut cbdt = vec![0, 3, 0, 0]; // CBDT header
        let off = cbdt.len() as u32;
        cbdt.extend([4u8, 5, 1, 2, 6]); // height 4, width 5, bearing 1/2, advance 6
        cbdt.extend((png.len() as u32).to_be_bytes());
        cbdt.extend(png);
        let img_len = (cbdt.len() as u32) - off;
        let mut c = vec![0, 3, 0, 0];
        c.extend(1u32.to_be_bytes()); // one size
        // BitmapSize: array at offset 8 + 48 = 56
        let mut rec = vec![0u8; 48];
        rec[0..4].copy_from_slice(&56u32.to_be_bytes());
        rec[8..12].copy_from_slice(&1u32.to_be_bytes());
        rec[40..42].copy_from_slice(&7u16.to_be_bytes());
        rec[42..44].copy_from_slice(&7u16.to_be_bytes());
        rec[44] = 109;
        c.extend(rec);
        // IndexSubTableArray: glyphs 7..7, subtable 8 bytes further on
        c.extend(7u16.to_be_bytes());
        c.extend(7u16.to_be_bytes());
        c.extend(8u32.to_be_bytes());
        // IndexSubTable format 1: image 17, data at offset `off`, two offsets
        c.extend(1u16.to_be_bytes());
        c.extend(17u16.to_be_bytes());
        c.extend(off.to_be_bytes());
        c.extend(0u32.to_be_bytes());
        c.extend(img_len.to_be_bytes());
        (c, cbdt)
    }

    #[test]
    fn retrouve_le_png_et_les_metriques() {
        let (c, d) = tables();
        let g = find(&c, &d, 7).unwrap().unwrap();
        assert_eq!((g.ppem, g.width, g.height, g.bearing_x, g.bearing_y, g.advance), (109, 5, 4, 1, 2, 6));
        assert_eq!(g.png, &[0x89, b'P', b'N', b'G', 1, 2, 3]);
        assert_eq!(find(&c, &d, 8).unwrap(), None);
    }

    #[test]
    fn tables_tronquees_ne_font_pas_planter() {
        let (c, d) = tables();
        for n in 0..c.len() {
            let _ = find(&c[..n], &d, 7);
        }
        for n in 0..d.len() {
            let _ = find(&c, &d[..n], 7);
        }
    }
}
