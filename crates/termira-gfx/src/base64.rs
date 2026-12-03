//! Lenient base64 (RFC 4648): standard and URL alphabets, whitespace ignored, padding optional.

const ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Decodes `input`. ASCII whitespace bytes are ignored; decoding stops at the first `=`.
/// Returns `None` if an illegal character is encountered or if the remainder has length 1 modulo 4.
pub fn decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3 + 3);
    let (mut acc, mut n) = (0u32, 0u32);
    for &c in input {
        if c.is_ascii_whitespace() {
            continue;
        }
        if c == b'=' {
            break;
        }
        acc = (acc << 6) | val(c)? as u32;
        n += 1;
        if n == 4 {
            out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            acc = 0;
            n = 0;
        }
    }
    match n {
        0 => {}
        1 => return None,
        2 => out.push((acc >> 4) as u8),
        _ => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
    }
    Some(out)
}

/// Encodes to standard base64 with padding.
pub fn encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let v = ((ch[0] as u32) << 16) | ((*ch.get(1).unwrap_or(&0) as u32) << 8) | *ch.get(2).unwrap_or(&0) as u32;
        s.push(ENC[(v >> 18) as usize & 63] as char);
        s.push(ENC[(v >> 12) as usize & 63] as char);
        s.push(if ch.len() > 1 { ENC[(v >> 6) as usize & 63] as char } else { '=' });
        s.push(if ch.len() > 2 { ENC[v as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour() {
        for n in 0..40usize {
            let d: Vec<u8> = (0..n).map(|i| (i * 7 + 3) as u8).collect();
            assert_eq!(decode(encode(&d).as_bytes()).unwrap(), d);
            assert_eq!(decode(encode(&d).trim_end_matches('=').as_bytes()).unwrap(), d);
        }
    }

    #[test]
    fn invalide() {
        assert!(decode(b"ab$d").is_none());
        assert!(decode(b"a").is_none());
        assert_eq!(decode(b"Zm9v\nYmFy").unwrap(), b"foobar");
    }
}
