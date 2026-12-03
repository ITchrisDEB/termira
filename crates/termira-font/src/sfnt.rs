//! sfnt container: table directory, .ttc/.otc collections.

use crate::error::{FontError, Result};
use crate::reader::Reader;

/// Maximum number of tables accepted in a directory.
const MAX_TABLES: u16 = 512;
/// Maximum number of fonts in a collection.
const MAX_FONTS: u32 = 4096;

/// Table directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableRecord {
    pub tag: [u8; 4],
    pub offset: u32,
    pub length: u32,
}

/// Number of fonts contained (1 for a simple sfnt, N for a collection).
pub fn font_count(data: &[u8]) -> Result<u32> {
    let mut r = Reader::new(data);
    let magic = r.u32()?;
    if magic == 0x7474_6366 {
        r.skip(4)?; // version
        let n = r.u32()?;
        if n == 0 || n > MAX_FONTS {
            return Err(FontError::Invalid("collection font count"));
        }
        Ok(n)
    } else if is_sfnt_magic(magic) {
        Ok(1)
    } else {
        Err(FontError::BadMagic(magic))
    }
}

fn is_sfnt_magic(m: u32) -> bool {
    matches!(m, 0x0001_0000 | 0x7472_7565 | 0x4F54_544F)
}

/// Offset of the directory of font `index` (0 if this is not a collection).
pub fn directory_offset(data: &[u8], index: u32) -> Result<usize> {
    let count = font_count(data)?;
    if index >= count {
        return Err(FontError::IndexOutOfRange { index, count });
    }
    if Reader::new(data).u32()? == 0x7474_6366 {
        let mut r = Reader::at(data, 12 + 4 * index as usize);
        Ok(r.u32()? as usize)
    } else {
        Ok(0)
    }
}

/// Parses a table directory located at `offset`; does not check that the tables fit in `data`.
pub fn parse_directory(data: &[u8], offset: usize) -> Result<(u32, Vec<TableRecord>)> {
    let mut r = Reader::at(data, offset);
    let version = r.u32()?;
    if !is_sfnt_magic(version) {
        return Err(FontError::BadMagic(version));
    }
    let n = r.u16()?;
    if n == 0 || n > MAX_TABLES {
        return Err(FontError::Invalid("table count"));
    }
    r.skip(6)?;
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let b = r.bytes(4)?;
        let tag = [b[0], b[1], b[2], b[3]];
        r.skip(4)?; // checksum (not verified)
        let offset = r.u32()?;
        let length = r.u32()?;
        out.push(TableRecord { tag, offset, length });
    }
    Ok((version, out))
}

/// Opened sfnt font: access to the bytes of each table.
pub struct Sfnt<'a> {
    data: &'a [u8],
    records: Vec<TableRecord>,
    /// True for a font with PostScript outlines (`OTTO`).
    pub is_cff: bool,
}

impl<'a> Sfnt<'a> {
    /// Opens font `index` of `data`.
    pub fn parse(data: &'a [u8], index: u32) -> Result<Self> {
        let off = directory_offset(data, index)?;
        let (version, records) = parse_directory(data, off)?;
        Ok(Self { data, records, is_cff: version == 0x4F54_544F })
    }

    /// Bytes of a table, or `None` if it is missing or outside the file.
    pub fn table(&self, tag: &[u8; 4]) -> Option<&'a [u8]> {
        let rec = self.records.iter().find(|r| &r.tag == tag)?;
        let start = rec.offset as usize;
        let end = start.checked_add(rec.length as usize)?;
        self.data.get(start..end)
    }

    /// Like [`Sfnt::table`] but with an error that distinguishes “missing” from “truncated”.
    pub fn require(&self, tag: &[u8; 4], name: &'static str) -> Result<&'a [u8]> {
        if !self.records.iter().any(|r| &r.tag == tag) {
            return Err(FontError::MissingTable(name));
        }
        self.table(tag).ok_or(FontError::Truncated(name))
    }

    /// Position (offset, length) of a table in the file.
    pub fn range(&self, tag: &[u8; 4]) -> Option<std::ops::Range<usize>> {
        let t = self.table(tag)?;
        let start = (t.as_ptr() as usize).checked_sub(self.data.as_ptr() as usize)?;
        Some(start..start + t.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrees_invalides() {
        assert!(matches!(font_count(&[]), Err(FontError::Truncated(_))));
        assert!(matches!(font_count(b"abcdefgh"), Err(FontError::BadMagic(_))));
        assert!(Sfnt::parse(&[0, 1, 0, 0, 0, 0], 0).is_err());
        let mut ttc = b"ttcf\0\x01\0\0\0\0\0\x01".to_vec();
        ttc.extend_from_slice(&[0, 0, 0, 0]);
        assert!(matches!(
            Sfnt::parse(&ttc, 3),
            Err(FontError::IndexOutOfRange { .. })
        ));
        assert!(Sfnt::parse(&ttc, 0).is_err());
    }
}
