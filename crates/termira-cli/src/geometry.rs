//! Parse window geometry (`WIDTHxHEIGHT[+X+Y]`) and fractions in 0.0-1.0.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

pub fn parse_geometry(s: &str) -> Result<Geometry, String> {
    let bad = || format!("invalid geometry `{s}` (expected WIDTHxHEIGHT or WIDTHxHEIGHT+X+Y)");
    let (size, pos) = match s.find(['+', '-']) {
        Some(i) => (&s[..i], Some(&s[i..])),
        None => (s, None),
    };
    let (w, h) = size.split_once(['x', 'X']).ok_or_else(bad)?;
    let width: u32 = w.parse().map_err(|_| bad())?;
    let height: u32 = h.parse().map_err(|_| bad())?;
    if width == 0 || height == 0 {
        return Err(bad());
    }
    let (mut x, mut y) = (None, None);
    if let Some(p) = pos {
        let mut nums = Vec::new();
        let mut cur = String::new();
        for c in p.chars() {
            if (c == '+' || c == '-') && !cur.is_empty() {
                nums.push(std::mem::take(&mut cur));
            }
            cur.push(c);
        }
        nums.push(cur);
        if nums.len() != 2 {
            return Err(bad());
        }
        x = Some(nums[0].trim_start_matches('+').parse().map_err(|_| bad())?);
        y = Some(nums[1].trim_start_matches('+').parse().map_err(|_| bad())?);
    }
    Ok(Geometry { width, height, x, y })
}

pub(crate) fn parse_unit(s: &str) -> Result<f32, String> {
    let v: f32 = s.parse().map_err(|_| format!("`{s}` is not a number"))?;
    if (0.0..=1.0).contains(&v) {
        Ok(v)
    } else {
        Err("value must be between 0.0 and 1.0".into())
    }
}
