//! Kitty graphics protocol: parsing of a sequence `APC G <keys=values> ; <payload> ST`.
//!
//! The structure follows Ghostty's port (src/terminal/kitty/graphics_command.zig, MIT):
//! a dense table indexed by the key letter, values either a single character or a number.

// [termira] File taken from the Ghostty project (https://github.com/ghostty-org/ghostty), rewritten in Rust
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// Original license: MIT (see third_party/ and VENDORED.md)
// Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors
// Modifications for termira: Zig-to-Rust port (non-incremental parser), signed i64 values, no allocator.

/// Value of a key: a single ASCII character (letter) or an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Val {
    Char(u8),
    Num(i64),
}

/// Parsed sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    vals: [Option<Val>; 52],
    /// Payload as received (base64 or encoded path), without the `;`.
    pub payload: Vec<u8>,
}

impl Default for Command {
    fn default() -> Self {
        Command { vals: [None; 52], payload: Vec::new() }
    }
}

fn slot(k: u8) -> Option<usize> {
    match k {
        b'a'..=b'z' => Some((k - b'a') as usize),
        b'A'..=b'Z' => Some(26 + (k - b'A') as usize),
        _ => None,
    }
}

impl Command {
    /// Parses the part that follows the `G` of `APC G`.
    pub fn parse(data: &[u8]) -> Result<Command, &'static str> {
        let (ctl, payload) = match data.iter().position(|&b| b == b';') {
            Some(i) => (&data[..i], &data[i + 1..]),
            None => (data, &data[data.len()..]),
        };
        let mut cmd = Command { payload: payload.to_vec(), ..Default::default() };
        for pair in ctl.split(|&b| b == b',') {
            if pair.is_empty() {
                continue;
            }
            let eq = pair.iter().position(|&b| b == b'=').ok_or("key without a value")?;
            let (k, v) = (&pair[..eq], &pair[eq + 1..]);
            if k.len() != 1 {
                return Err("multi-character key");
            }
            let val = if v.len() == 1 && v[0].is_ascii_alphabetic() {
                Val::Char(v[0])
            } else {
                let s = std::str::from_utf8(v).map_err(|_| "non-numeric value")?;
                Val::Num(s.parse::<i64>().map_err(|_| "non-numeric value")?)
            };
            if let Some(i) = slot(k[0]) {
                cmd.vals[i] = Some(val);
            }
        }
        Ok(cmd)
    }

    pub fn get(&self, k: u8) -> Option<Val> {
        self.vals[slot(k)?]
    }

    pub fn has(&self, k: u8) -> bool {
        self.get(k).is_some()
    }

    /// Integer value; a character yields its ASCII code.
    pub fn int(&self, k: u8) -> Option<i64> {
        self.get(k).map(|v| match v {
            Val::Char(c) => c as i64,
            Val::Num(n) => n,
        })
    }

    /// Unsigned 32-bit integer (0 if absent or out of range).
    pub fn u32(&self, k: u8) -> u32 {
        self.int(k).and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
    }

    /// Signed 32-bit integer (0 if absent or out of range).
    pub fn i32(&self, k: u8) -> i32 {
        self.int(k).and_then(|n| i32::try_from(n).ok()).unwrap_or(0)
    }

    /// Character, or `default` if absent or numeric.
    pub fn chr(&self, k: u8, default: u8) -> u8 {
        match self.get(k) {
            Some(Val::Char(c)) => c,
            _ => default,
        }
    }

    /// Action (`a=`), `t` by default.
    pub fn action(&self) -> u8 {
        self.chr(b'a', b't')
    }

    /// Quiet mode (`q=`): 0 everything, 1 no OK, 2 nothing.
    pub fn quiet(&self) -> u8 {
        self.u32(b'q').min(2) as u8
    }

    pub fn image_id(&self) -> u32 {
        self.u32(b'i')
    }
    pub fn image_number(&self) -> u32 {
        self.u32(b'I')
    }
    pub fn placement_id(&self) -> u32 {
        self.u32(b'p')
    }
    /// More chunks to come (`m=1`).
    pub fn more(&self) -> bool {
        self.u32(b'm') == 1
    }
}

/// Reply to write on the PTY.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
    pub id: u32,
    pub number: u32,
    pub placement: u32,
    /// `"OK"` or `"CODE: message"`.
    pub message: String,
}

impl Response {
    pub fn ok(&self) -> bool {
        self.message == "OK"
    }

    /// Should anything be emitted? Nothing is sent without an id or a number.
    pub fn addressable(&self) -> bool {
        self.id != 0 || self.number != 0
    }

    /// Encodes `ESC _ G i=…,I=…,p=… ; message ESC \`.
    pub fn encode(&self) -> Vec<u8> {
        let mut keys = Vec::new();
        if self.id != 0 {
            keys.push(format!("i={}", self.id));
        }
        if self.number != 0 {
            keys.push(format!("I={}", self.number));
        }
        if self.placement != 0 {
            keys.push(format!("p={}", self.placement));
        }
        format!("\x1b_G{};{}\x1b\\", keys.join(","), self.message).into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyse_basique() {
        let c = Command::parse(b"a=T,f=100,i=31,q=2,z=-5,m=1;QUJD").unwrap();
        assert_eq!(c.action(), b'T');
        assert_eq!(c.u32(b'f'), 100);
        assert_eq!(c.image_id(), 31);
        assert_eq!(c.quiet(), 2);
        assert_eq!(c.i32(b'z'), -5);
        assert!(c.more());
        assert_eq!(c.payload, b"QUJD");
    }

    #[test]
    fn defauts_et_erreurs() {
        let c = Command::parse(b"").unwrap();
        assert_eq!(c.action(), b't');
        assert_eq!(c.u32(b'i'), 0);
        assert!(Command::parse(b"a").is_err());
        assert!(Command::parse(b"ab=1").is_err());
        assert!(Command::parse(b"i=abc").is_err());
        assert!(Command::parse(b"i=99999999999999999999").is_err());
        // unknown key (digit) ignored
        assert!(Command::parse(b"1=2,i=3").is_ok());
    }

    #[test]
    fn reponse() {
        let r = Response { id: 3, number: 0, placement: 2, message: "OK".into() };
        assert_eq!(r.encode(), b"\x1b_Gi=3,p=2;OK\x1b\\");
        assert!(!Response::default().addressable());
    }
}
