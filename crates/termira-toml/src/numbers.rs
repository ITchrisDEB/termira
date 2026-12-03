//! Parsing of bare scalars: integers, floats, dates, and times.

use crate::datetime::Datetime;
use crate::error::Error;
use crate::value::Value;

/// Can a character be part of a bare scalar token?
pub(crate) fn is_token_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'_' | b'.' | b':')
}

/// Does the token look like a date or a time?
pub(crate) fn looks_like_datetime(tok: &str) -> bool {
    let b = tok.as_bytes();
    (b.len() >= 3 && b[2] == b':' && b[0].is_ascii_digit() && b[1].is_ascii_digit())
        || (b.len() >= 10 && b[4] == b'-' && b[..4].iter().all(u8::is_ascii_digit))
}

/// Parses a bare scalar token (booleans excluded) located at `start`.
pub(crate) fn parse_scalar(src: &str, start: usize, tok: &str) -> Result<Value, Error> {
    if looks_like_datetime(tok) {
        return tok.parse::<Datetime>().map(Value::Datetime).map_err(|m| {
            Error::new(src, start, format!("invalid date-time: {m}"))
                .with_expected("YYYY-MM-DD, HH:MM:SS or YYYY-MM-DDTHH:MM:SS[.frac][Z|±HH:MM]")
        });
    }
    number(src, start, tok)
}

fn err(src: &str, start: usize, msg: &str, expected: &str) -> Error {
    Error::new(src, start, msg.to_string()).with_expected(expected.to_string())
}

/// Digits (according to `ok`) separated by isolated `_`. Returns the end.
fn scan(b: &[u8], mut i: usize, ok: fn(u8) -> bool) -> Option<usize> {
    if !b.get(i).is_some_and(|&c| ok(c)) {
        return None;
    }
    while i < b.len() {
        if ok(b[i]) || (b[i] == b'_' && b.get(i + 1).is_some_and(|&c| ok(c))) {
            i += 1;
        } else {
            break;
        }
    }
    Some(i)
}

fn number(src: &str, start: usize, tok: &str) -> Result<Value, Error> {
    let b = tok.as_bytes();
    let (neg, signed, body) = match b.first() {
        Some(b'-') => (true, true, &tok[1..]),
        Some(b'+') => (false, true, &tok[1..]),
        _ => (false, false, tok),
    };
    match body {
        "inf" => return Ok(Value::Float(if neg { f64::NEG_INFINITY } else { f64::INFINITY })),
        "nan" => return Ok(Value::Float(if neg { -f64::NAN } else { f64::NAN })),
        _ => {}
    }
    let radix = match body.get(..2) {
        Some("0x") => 16,
        Some("0o") => 8,
        Some("0b") => 2,
        _ => 10,
    };
    if radix != 10 {
        if signed {
            return Err(err(src, start, "sign not allowed before a hexadecimal, octal, or binary integer", "unsigned integer"));
        }
        let digits = &body[2..];
        let ok: fn(u8) -> bool = match radix {
            16 => |c| c.is_ascii_hexdigit(),
            8 => |c| (b'0'..=b'7').contains(&c),
            _ => |c| c == b'0' || c == b'1',
        };
        if scan(digits.as_bytes(), 0, ok) != Some(digits.len()) {
            return Err(err(src, start, "invalid integer", "digits valid for the base, `_` only between two digits"));
        }
        let clean = digits.replace('_', "");
        return match u64::from_str_radix(&clean, radix) {
            Ok(v) if i64::try_from(v).is_ok() => Ok(Value::Integer(v as i64)),
            _ => Err(err(src, start, "integer out of range (i64)", "value between -2^63 and 2^63-1")),
        };
    }
    let bb = body.as_bytes();
    let invalid = || {
        err(src, start, &format!("invalid value `{tok}`"), "integer, float, boolean, date, or quoted string")
    };
    let Some(mut i) = scan(bb, 0, |c| c.is_ascii_digit()) else {
        return Err(invalid());
    };
    let int_part = body[..i].replace('_', "");
    if int_part.len() > 1 && int_part.starts_with('0') {
        return Err(err(src, start, "leading zeros not allowed", "integer without a leading zero (0 alone is allowed)")
            .with_suggestion(format!("write {}", int_part.trim_start_matches('0'))));
    }
    let mut float = false;
    if bb.get(i) == Some(&b'.') {
        float = true;
        i = scan(bb, i + 1, |c| c.is_ascii_digit()).ok_or_else(|| {
            err(src, start, "digits expected on both sides of the decimal point", "e.g. 1.0 or 0.5")
        })?;
    }
    if matches!(bb.get(i), Some(b'e' | b'E')) {
        float = true;
        let mut j = i + 1;
        if matches!(bb.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        i = scan(bb, j, |c| c.is_ascii_digit())
            .ok_or_else(|| err(src, start, "invalid exponent", "digits after `e`"))?;
    }
    if i != bb.len() {
        return Err(invalid());
    }
    let clean = tok.replace('_', "");
    if float {
        return clean
            .parse::<f64>()
            .map(Value::Float)
            .map_err(|_| err(src, start, "invalid float", "e.g. 3.14 or 1e-6"));
    }
    match clean.parse::<i128>().ok().and_then(|v| i64::try_from(v).ok()) {
        Some(v) => Ok(Value::Integer(v)),
        None => Err(err(src, start, "integer out of range (i64)", "value between -2^63 and 2^63-1")),
    }
}
