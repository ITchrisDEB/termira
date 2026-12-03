//! Decoding of a `%output` value: tmux replaces bytes < 0x20 and `\` with `\ooo` (octal).
//!
//! Source: the tmux(1) manual page, CONTROL MODE section, and the "Control Mode" wiki. The encoding is
//! `\` followed by 3 octal digits. The decoder is lenient but never panics:
//! * a `\` that is not followed by 3 valid octal digits (<= `\377`) is kept as-is
//!   and counted in `bad_escapes`;
//! * a raw byte < 0x20 cannot come from tmux (it would have escaped it): it is dropped
//!   (`raw_dropped`), which stops a forged stream from slipping unescaped carriage returns or ESC
//!   into the value.

/// Counts of anomalies seen during decoding.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DecodeStats {
    pub bad_escapes: u32,
    pub raw_dropped: u32,
    /// True if the output was truncated to `max` bytes.
    pub truncated: bool,
}

/// Decodes `value` into `out` (appended), stopping after `max` bytes have been added.
pub fn decode_output(value: &[u8], out: &mut Vec<u8>, max: usize) -> DecodeStats {
    let mut st = DecodeStats::default();
    let start = out.len();
    let mut i = 0;
    while i < value.len() {
        if out.len() - start >= max {
            st.truncated = true;
            break;
        }
        let b = value[i];
        if b == b'\\' {
            if let Some(v) = octal3(value.get(i + 1..i + 4)) {
                out.push(v);
                i += 4;
            } else {
                st.bad_escapes = st.bad_escapes.saturating_add(1);
                out.push(b'\\');
                i += 1;
            }
        } else if b < 0x20 {
            st.raw_dropped = st.raw_dropped.saturating_add(1);
            i += 1;
        } else {
            out.push(b);
            i += 1;
        }
    }
    st
}

fn octal3(d: Option<&[u8]>) -> Option<u8> {
    let d = d?;
    if d.len() != 3 || !d.iter().all(|c| (b'0'..=b'7').contains(c)) || d[0] > b'3' {
        return None;
    }
    Some(((d[0] - b'0') << 6) | ((d[1] - b'0') << 3) | (d[2] - b'0'))
}

/// Inverse encoding (tmux's); used by tests and fuzzing.
pub fn encode_output(data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(data.len());
    for &b in data {
        if b < 0x20 || b == b'\\' {
            v.extend_from_slice(format!("\\{b:03o}").as_bytes());
        } else {
            v.push(b);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(s: &[u8]) -> (Vec<u8>, DecodeStats) {
        let mut o = Vec::new();
        let st = decode_output(s, &mut o, 1 << 20);
        (o, st)
    }

    #[test]
    fn exemple_du_wiki() {
        let (o, st) = dec(b"ls /\\015\\015\\012");
        assert_eq!(o, b"ls /\r\r\n");
        assert_eq!(st, DecodeStats::default());
    }

    #[test]
    fn antislash_et_echappement() {
        assert_eq!(dec(b"\\134").0, b"\\");
        assert_eq!(dec(b"\\033[1m").0, b"\x1b[1m");
    }

    #[test]
    fn echappements_invalides_conserves() {
        for s in [&b"\\"[..], b"\\1", b"\\12", b"\\400", b"\\089", b"\\x41", b"a\\"] {
            let (o, st) = dec(s);
            assert_eq!(o, s, "{s:?}");
            assert!(st.bad_escapes >= 1);
        }
    }

    #[test]
    fn octets_bruts_de_controle_jetes() {
        let (o, st) = dec(b"a\x1bb\rc\x00d");
        assert_eq!(o, b"abcd");
        assert_eq!(st.raw_dropped, 3);
    }

    #[test]
    fn troncature() {
        let mut o = Vec::new();
        let st = decode_output(b"abcdefgh", &mut o, 3);
        assert_eq!(o, b"abc");
        assert!(st.truncated);
    }

    #[test]
    fn aller_retour_tous_les_octets() {
        let all: Vec<u8> = (0..=255).collect();
        let (o, st) = dec(&encode_output(&all));
        assert_eq!(o, all);
        assert_eq!(st, DecodeStats::default());
    }
}
