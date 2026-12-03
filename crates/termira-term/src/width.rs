//! Display width of a character in cells (0, 1, or 2), provided by `termira-unicode` (Unicode 18).

/// Width of a character: 0 (combining, format), 1, or 2 (wide, emoji).
pub fn char_width(c: char) -> usize {
    termira_unicode::char_width(c) as usize
}

/// Like `unicode-width`: `None` for a control character.
pub fn width_opt(c: char) -> Option<usize> {
    let u = c as u32;
    if u < 0x20 || (0x7f..0xa0).contains(&u) { None } else { Some(char_width(c)) }
}

pub fn str_width(s: &str) -> usize {
    termira_unicode::str_width(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths() {
        assert_eq!(char_width('a'), 1);
        assert_eq!(char_width('é'), 1);
        assert_eq!(char_width('\u{0301}'), 0);
        assert_eq!(char_width('漢'), 2);
        assert_eq!(char_width('한'), 2);
        assert_eq!(char_width('😀'), 2);
        assert_eq!(char_width('\u{200d}'), 0);
        assert_eq!(str_width("ab漢"), 4);
        assert_eq!(width_opt('\n'), None);
    }
}
