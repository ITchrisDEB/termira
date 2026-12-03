//! Terminal cell width of a character (compact approximation, without a full Unicode
//! table: 0 for common marks and format characters, 2 for wide CJK/emoji
//! blocks, 1 otherwise).

/// Zero-width ranges (combining marks, joiners, variation selectors).
const ZERO: &[(u32, u32)] = &[
    (0x0300, 0x036F),
    (0x0483, 0x0489),
    (0x0591, 0x05BD),
    (0x0610, 0x061A),
    (0x064B, 0x065F),
    (0x0E31, 0x0E31),
    (0x0E34, 0x0E3A),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x200B, 0x200F),
    (0x2028, 0x202E),
    (0x2060, 0x2064),
    (0x20D0, 0x20FF),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0xFEFF, 0xFEFF),
    (0xE0100, 0xE01EF),
];

/// Double-width ranges.
const WIDE: &[(u32, u32)] = &[
    (0x1100, 0x115F),
    (0x2E80, 0x303E),
    (0x3041, 0x33FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xA000, 0xA4CF),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE30, 0xFE6F),
    (0xFF00, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x1F300, 0x1F64F),
    (0x1F900, 0x1F9FF),
    (0x20000, 0x3FFFD),
];

fn within(t: &[(u32, u32)], c: u32) -> bool {
    t.iter().any(|&(a, b)| (a..=b).contains(&c))
}

/// Number of cells occupied by `c` (0, 1, or 2).
pub fn char_cells(c: char) -> usize {
    let u = c as u32;
    if u < 0x300 {
        return 1;
    }
    if within(ZERO, u) {
        0
    } else if within(WIDE, u) {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn largeurs() {
        assert_eq!(char_cells('a'), 1);
        assert_eq!(char_cells('\u{301}'), 0);
        assert_eq!(char_cells('漢'), 2);
        assert_eq!(char_cells('\u{FE0F}'), 0);
        assert_eq!(char_cells('😀'), 2);
    }
}
