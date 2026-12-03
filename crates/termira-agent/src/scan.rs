//! Extracts OSC sequences from a byte stream (in chunks), to
//! feed [`crate::osc::OscParser`] when a VT parser is not already available
//! (otherwise call `OscParser::parse` directly).

const MAX_OSC: usize = 8192;

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Ground,
    Esc,
    Osc,
    OscEsc,
}

pub struct OscScanner {
    st: St,
    buf: Vec<u8>,
    overflow: bool,
}

impl Default for OscScanner {
    fn default() -> Self {
        OscScanner { st: St::Ground, buf: Vec::new(), overflow: false }
    }
}

impl OscScanner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the complete OSC bodies found in `data`.
    pub fn feed(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for &b in data {
            self.step(b, &mut out);
        }
        out
    }

    fn emit(&mut self, out: &mut Vec<Vec<u8>>) {
        if !self.overflow {
            out.push(std::mem::take(&mut self.buf));
        }
        self.buf.clear();
        self.st = St::Ground;
    }

    fn step(&mut self, b: u8, out: &mut Vec<Vec<u8>>) {
        match self.st {
            St::Ground => {
                if b == 0x1b {
                    self.st = St::Esc;
                }
            }
            St::Esc => match b {
                b']' => {
                    self.buf.clear();
                    self.overflow = false;
                    self.st = St::Osc;
                }
                0x1b => {}
                _ => self.st = St::Ground,
            },
            St::Osc => match b {
                0x07 => self.emit(out),
                0x1b => self.st = St::OscEsc,
                0x18 | 0x1a => {
                    self.buf.clear();
                    self.st = St::Ground;
                }
                _ => {
                    if self.buf.len() >= MAX_OSC {
                        self.overflow = true;
                    } else {
                        self.buf.push(b);
                    }
                }
            },
            St::OscEsc => match b {
                b'\\' => self.emit(out),
                _ => {
                    // ESC followed by something else: the OSC is abandoned.
                    self.buf.clear();
                    self.st = St::Ground;
                    self.step(0x1b, out);
                    self.step(b, out);
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bel_and_st_terminators() {
        let mut s = OscScanner::new();
        let r = s.feed(b"abc\x1b]9;un\x07xx\x1b]777;notify;t;b\x1b\\yy");
        assert_eq!(r, vec![b"9;un".to_vec(), b"777;notify;t;b".to_vec()]);
    }

    #[test]
    fn split_across_chunks() {
        let mut s = OscScanner::new();
        assert!(s.feed(b"\x1b]9;hel").is_empty());
        assert!(s.feed(b"lo\x1b").is_empty());
        assert_eq!(s.feed(b"\\"), vec![b"9;hello".to_vec()]);
    }

    #[test]
    fn aborted_by_can() {
        let mut s = OscScanner::new();
        assert!(s.feed(b"\x1b]9;x\x18\x07").is_empty());
    }

    #[test]
    fn csi_is_ignored() {
        let mut s = OscScanner::new();
        assert!(s.feed(b"\x1b[31mtext\x1b[0m").is_empty());
    }

    #[test]
    fn overlong_osc_dropped() {
        let mut s = OscScanner::new();
        let mut d = b"\x1b]9;".to_vec();
        d.resize(d.len() + MAX_OSC + 10, b'a');
        d.push(0x07);
        assert!(s.feed(&d).is_empty());
        assert_eq!(s.feed(b"\x1b]9;ok\x07"), vec![b"9;ok".to_vec()]);
    }

    #[test]
    fn esc_inside_osc_restarts() {
        let mut s = OscScanner::new();
        assert_eq!(s.feed(b"\x1b]9;a\x1b]9;b\x07"), vec![b"9;b".to_vec()]);
    }
}
