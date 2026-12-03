//! Big-endian binary reading with systematic bounds checks.

use crate::error::{FontError, Result};

/// Read cursor over a byte buffer; any out-of-bounds read returns `Truncated`.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Cursor at the start of `data`.
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Cursor positioned at `pos` (an out-of-bounds position fails on the first read).
    pub fn at(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    /// Current position.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Advances by `n` bytes.
    pub fn skip(&mut self, n: usize) -> Result<()> {
        let end = self.pos.checked_add(n).ok_or(FontError::Truncated("skip"))?;
        if end > self.data.len() {
            return Err(FontError::Truncated("skip"));
        }
        self.pos = end;
        Ok(())
    }

    /// Reads `n` bytes.
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(FontError::Truncated("bytes"))?;
        let s = self.data.get(self.pos..end).ok_or(FontError::Truncated("bytes"))?;
        self.pos = end;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8> {
        let b = *self.data.get(self.pos).ok_or(FontError::Truncated("u8"))?;
        self.pos += 1;
        Ok(b)
    }

    pub fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }

    pub fn u24(&mut self) -> Result<u32> {
        let b = self.bytes(3)?;
        Ok(u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }

    pub fn u32(&mut self) -> Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// `u16` at offset `off`, or `Truncated`.
pub fn u16_at(data: &[u8], off: usize) -> Result<u16> {
    Reader::at(data, off).u16()
}

/// `i16` at offset `off`, or `Truncated`.
pub fn i16_at(data: &[u8], off: usize) -> Result<i16> {
    Reader::at(data, off).i16()
}

/// `u32` at offset `off`, or `Truncated`.
pub fn u32_at(data: &[u8], off: usize) -> Result<u32> {
    Reader::at(data, off).u32()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lectures_et_bornes() {
        let mut r = Reader::new(&[0, 1, 0xFF, 0xFE, 9]);
        assert_eq!(r.u16().unwrap(), 1);
        assert_eq!(r.i16().unwrap(), -2);
        assert_eq!(r.u8().unwrap(), 9);
        assert!(r.u8().is_err());
        assert!(u32_at(&[1, 2, 3], 0).is_err());
        assert!(u16_at(&[1, 2, 3], usize::MAX).is_err());
        assert!(Reader::at(&[], usize::MAX).bytes(2).is_err());
    }
}
