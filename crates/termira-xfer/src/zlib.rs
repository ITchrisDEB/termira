//! zlib "no compression" (stored blocks, RFC 1950/1951): a valid stream that any zlib reader accepts, with no compression
//! algorithm. Used to reply when a client asks for `compression=zlib`; decompression goes through `termira_gfx::inflate`.

/// Incremental Adler-32 checksum.
#[derive(Debug, Clone, Copy)]
pub struct Adler32 {
    a: u32,
    b: u32,
}

impl Default for Adler32 {
    fn default() -> Self {
        Adler32 { a: 1, b: 0 }
    }
}

impl Adler32 {
    pub fn update(&mut self, data: &[u8]) {
        for &x in data {
            self.a = (self.a + x as u32) % 65521;
            self.b = (self.b + self.a) % 65521;
        }
    }

    pub fn value(&self) -> u32 {
        (self.b << 16) | self.a
    }
}

/// Streaming encoder of stored blocks.
#[derive(Debug, Default)]
pub struct StoredZlib {
    started: bool,
    adler: Adler32,
}

impl StoredZlib {
    /// Appends `chunk` (at most 65535 bytes); returns the bytes to transmit.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<u8> {
        assert!(chunk.len() <= 65535);
        let mut out = Vec::with_capacity(chunk.len() + 7);
        if !self.started {
            out.extend_from_slice(&[0x78, 0x01]);
            self.started = true;
        }
        self.adler.update(chunk);
        let n = chunk.len() as u16;
        out.push(0); // BFINAL=0, BTYPE=00
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&(!n).to_le_bytes());
        out.extend_from_slice(chunk);
        out
    }

    /// Empty final block and checksum.
    pub fn finish(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.started {
            out.extend_from_slice(&[0x78, 0x01]);
            self.started = true;
        }
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
        out.extend_from_slice(&self.adler.value().to_be_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(chunks: &[&[u8]]) -> Vec<u8> {
        let mut z = StoredZlib::default();
        let mut wire = Vec::new();
        for c in chunks {
            wire.extend(z.push(c));
        }
        wire.extend(z.finish());
        termira_gfx::inflate::zlib_decompress(&wire, 1 << 24).expect("valid zlib stream")
    }

    #[test]
    fn aller_retour_par_le_decompresseur_du_depot() {
        assert_eq!(roundtrip(&[]), b"");
        assert_eq!(roundtrip(&[b"hello"]), b"hello");
        assert_eq!(roundtrip(&[b"he", b"llo ", b"", b"world"]), b"hello world");
        let big = vec![0xabu8; 65535];
        assert_eq!(roundtrip(&[&big, b"x"]).len(), 65536);
    }

    #[test]
    fn adler32_connu() {
        let mut a = Adler32::default();
        a.update(b"Wikipedia");
        assert_eq!(a.value(), 0x11E6_0398); // classic example
    }
}
