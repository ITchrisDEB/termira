//! Byte search helpers (replacement for the `memchr` crate).

pub fn memchr(needle: u8, hay: &[u8]) -> Option<usize> {
    hay.iter().position(|b| *b == needle)
}

pub fn memchr_iter(needle: u8, hay: &[u8]) -> MemchrIter<'_> {
    MemchrIter { needle, hay, front: 0, back: hay.len() }
}

pub struct MemchrIter<'a> {
    needle: u8,
    hay: &'a [u8],
    front: usize,
    back: usize,
}

impl Iterator for MemchrIter<'_> {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        while self.front < self.back {
            let i = self.front;
            self.front += 1;
            if self.hay[i] == self.needle {
                return Some(i);
            }
        }
        None
    }
}

impl DoubleEndedIterator for MemchrIter<'_> {
    fn next_back(&mut self) -> Option<usize> {
        while self.front < self.back {
            self.back -= 1;
            if self.hay[self.back] == self.needle {
                return Some(self.back);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds() {
        let h = b"a\x1bb\x1bc";
        assert_eq!(memchr(0x1b, h), Some(1));
        assert_eq!(memchr_iter(0x1b, h).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(memchr_iter(0x1b, h).rev().collect::<Vec<_>>(), vec![3, 1]);
    }
}
