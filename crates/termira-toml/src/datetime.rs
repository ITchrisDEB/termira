//! TOML dates and times (offset date-time, local, date, time).

use std::fmt;
use std::str::FromStr;

/// Calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

/// Time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Time {
    pub hour: u8,
    pub minute: u8,
    /// 0 to 60 (leap second allowed).
    pub second: u8,
    pub nanosecond: u32,
}

/// Time offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Offset {
    /// `Z` (UTC).
    Z,
    /// Offset in minutes (`+09:00` = 540).
    Custom(i16),
}

/// TOML date-time value. The four TOML variants are represented by
/// the presence of `date`, `time`, and `offset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Datetime {
    pub date: Option<Date>,
    pub time: Option<Time>,
    pub offset: Option<Offset>,
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
    }
}

fn digits(b: &[u8]) -> Option<u32> {
    if b.is_empty() || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(b.iter().fold(0u32, |a, d| a * 10 + u32::from(d - b'0')))
}

fn parse_date(b: &[u8]) -> Result<Date, String> {
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return Err("date expected in the format YYYY-MM-DD".into());
    }
    let (y, m, d) = (digits(&b[..4]), digits(&b[5..7]), digits(&b[8..10]));
    let (Some(y), Some(m), Some(d)) = (y, m, d) else {
        return Err("the date must contain only digits".into());
    };
    if !(1..=12).contains(&m) {
        return Err(format!("invalid month ({m}), expected 01 to 12"));
    }
    let max = days_in_month(y as u16, m as u8);
    if d < 1 || d > u32::from(max) {
        return Err(format!("invalid day ({d}) for this month, expected 01 to {max}"));
    }
    Ok(Date { year: y as u16, month: m as u8, day: d as u8 })
}

/// Returns the time and the number of bytes consumed.
fn parse_time(b: &[u8]) -> Result<(Time, usize), String> {
    if b.len() < 8 || b[2] != b':' || b[5] != b':' {
        return Err("time expected in the format HH:MM:SS".into());
    }
    let (h, m, s) = (digits(&b[..2]), digits(&b[3..5]), digits(&b[6..8]));
    let (Some(h), Some(m), Some(s)) = (h, m, s) else {
        return Err("the time must contain only digits".into());
    };
    if h > 23 {
        return Err(format!("invalid hour ({h}), expected 00 to 23"));
    }
    if m > 59 {
        return Err(format!("invalid minute ({m}), expected 00 to 59"));
    }
    if s > 60 {
        return Err(format!("invalid second ({s}), expected 00 to 60"));
    }
    let mut n = 8;
    let mut nanos = 0u32;
    if b.get(8) == Some(&b'.') {
        let start = 9;
        let mut end = start;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
        if end == start {
            return Err("digits expected after the seconds decimal point".into());
        }
        let mut scale = 100_000_000u32;
        for &d in &b[start..end.min(start + 9)] {
            nanos += u32::from(d - b'0') * scale;
            scale /= 10;
        }
        n = end;
    }
    Ok((Time { hour: h as u8, minute: m as u8, second: s as u8, nanosecond: nanos }, n))
}

impl FromStr for Datetime {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let b = s.as_bytes();
        let mut i = 0;
        let mut date = None;
        if b.len() >= 10 && b[4] == b'-' {
            date = Some(parse_date(&b[..10])?);
            i = 10;
            if i == b.len() {
                return Ok(Datetime { date, time: None, offset: None });
            }
            if !matches!(b[i], b'T' | b't' | b' ') {
                return Err("date-time separator expected (`T` or space)".into());
            }
            i += 1;
        }
        let (time, n) = parse_time(&b[i..])?;
        i += n;
        let mut offset = None;
        if i < b.len() {
            match b[i] {
                b'Z' | b'z' if i + 1 == b.len() => offset = Some(Offset::Z),
                b'+' | b'-' => {
                    let r = &b[i + 1..];
                    if r.len() != 5 || r[2] != b':' {
                        return Err("offset expected in the format +HH:MM or -HH:MM".into());
                    }
                    let (Some(h), Some(m)) = (digits(&r[..2]), digits(&r[3..5])) else {
                        return Err("invalid offset".into());
                    };
                    if h > 23 || m > 59 {
                        return Err("offset out of range".into());
                    }
                    let mins = (h * 60 + m) as i16;
                    offset = Some(Offset::Custom(if b[i] == b'-' { -mins } else { mins }));
                }
                _ => return Err("unexpected end of time".into()),
            }
        }
        if date.is_none() && offset.is_some() {
            return Err("a local time cannot have an offset".into());
        }
        Ok(Datetime { date, time: Some(time), offset })
    }
}

impl fmt::Display for Datetime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(d) = &self.date {
            write!(f, "{:04}-{:02}-{:02}", d.year, d.month, d.day)?;
        }
        if let Some(t) = &self.time {
            if self.date.is_some() {
                f.write_str("T")?;
            }
            write!(f, "{:02}:{:02}:{:02}", t.hour, t.minute, t.second)?;
            if t.nanosecond != 0 {
                let s = format!("{:09}", t.nanosecond);
                write!(f, ".{}", s.trim_end_matches('0'))?;
            }
        }
        match self.offset {
            Some(Offset::Z) => f.write_str("Z")?,
            Some(Offset::Custom(m)) => {
                let sign = if m < 0 { '-' } else { '+' };
                write!(f, "{sign}{:02}:{:02}", m.abs() / 60, m.abs() % 60)?;
            }
            None => {}
        }
        Ok(())
    }
}
