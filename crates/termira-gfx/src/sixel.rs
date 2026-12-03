//! Sixel decoder (DCS `q`): palette (RGB and HLS), repetition `!`, raster attributes `"`,
//! carriage return `$` and band skip `-`. Unpainted pixels stay transparent.

use crate::image::Image;

const MAX_PARAMS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Data,
    Raster,
    Color,
    Repeat,
}

/// Incremental decoder: `put` for each byte of the DCS string, then `finish`.
pub struct SixelDecoder {
    palette: Vec<u32>,
    color: usize,
    x: usize,
    band: usize,
    rows: Vec<Vec<u32>>,
    max_x: usize,
    min_w: usize,
    min_h: usize,
    mode: Mode,
    params: Vec<u32>,
    num: Option<u32>,
    repeat: usize,
    max_side: usize,
    max_pixels: usize,
    full: bool,
    /// Value of P2 (1 = transparent background). Unpainted pixels always stay transparent.
    pub p2: u16,
}

fn rgb(r: u32, g: u32, b: u32) -> u32 {
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

fn pct(v: u32) -> u32 {
    v.min(100) * 255 / 100
}

fn hls(h: u32, l: u32, s: u32) -> u32 {
    // Teinte DEC : bleu = 0°, rouge = 120°, vert = 240°.
    let h = ((h % 360) + 240) % 360;
    let (l, s) = (l.min(100) as f32 / 100.0, s.min(100) as f32 / 100.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h as f32 / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m) * 255.0 + 0.5).clamp(0.0, 255.0) as u32;
    rgb(f(r), f(g), f(b))
}

fn default_palette() -> Vec<u32> {
    const P: [(u32, u32, u32); 16] = [
        (0, 0, 0),
        (20, 20, 80),
        (80, 13, 13),
        (20, 80, 20),
        (80, 20, 80),
        (20, 80, 80),
        (80, 80, 20),
        (53, 53, 53),
        (26, 26, 26),
        (33, 33, 60),
        (60, 26, 26),
        (33, 60, 33),
        (60, 33, 60),
        (33, 60, 60),
        (60, 60, 33),
        (80, 80, 80),
    ];
    let mut v: Vec<u32> = P.iter().map(|&(r, g, b)| rgb(pct(r), pct(g), pct(b))).collect();
    v.resize(256, rgb(0, 0, 0));
    v
}

impl SixelDecoder {
    /// `p2`: second DCS parameter; `max_side`: maximum side; `max_pixels`: maximum area.
    pub fn new(p2: u16, max_side: u32, max_pixels: usize) -> Self {
        SixelDecoder {
            palette: default_palette(),
            color: 0,
            x: 0,
            band: 0,
            rows: Vec::new(),
            max_x: 0,
            min_w: 0,
            min_h: 0,
            mode: Mode::Data,
            params: Vec::new(),
            num: None,
            repeat: 1,
            max_side: max_side as usize,
            max_pixels,
            full: false,
            p2,
        }
    }

    fn end_params(&mut self) {
        if self.num.is_some() || !self.params.is_empty() {
            let n = self.num.take().unwrap_or(0);
            self.params.push(n);
        }
        let p = std::mem::take(&mut self.params);
        match self.mode {
            Mode::Raster => {
                if p.len() >= 4 {
                    self.min_w = (p[2] as usize).min(self.max_side);
                    self.min_h = (p[3] as usize).min(self.max_side);
                }
            }
            Mode::Color => {
                if let Some(&c) = p.first() {
                    self.color = c as usize % 256;
                }
                if p.len() >= 5 {
                    self.palette[self.color] = match p[1] {
                        1 => hls(p[2], p[3], p[4]),
                        2 => rgb(pct(p[2]), pct(p[3]), pct(p[4])),
                        _ => self.palette[self.color],
                    };
                }
            }
            Mode::Repeat => {
                self.repeat = p.first().map_or(1, |&n| n.max(1) as usize);
            }
            Mode::Data => {}
        }
        self.mode = Mode::Data;
    }

    fn paint(&mut self, bits: u8, count: usize) {
        let count = count.min(self.max_side.saturating_sub(self.x));
        if count == 0 || self.full {
            return;
        }
        let y0 = self.band * 6;
        if y0 + 6 > self.max_side {
            self.full = true;
            return;
        }
        let new_w = (self.x + count).max(self.max_x);
        if new_w.saturating_mul(y0 + 6) > self.max_pixels {
            self.full = true;
            return;
        }
        while self.rows.len() < y0 + 6 {
            self.rows.push(Vec::new());
        }
        let c = self.palette[self.color];
        for i in 0..6 {
            if bits & (1 << i) != 0 {
                let row = &mut self.rows[y0 + i];
                if row.len() < self.x + count {
                    row.resize(self.x + count, 0);
                }
                row[self.x..self.x + count].fill(c);
            }
        }
        self.max_x = new_w;
        self.x += count;
    }

    /// Consumes one byte of the DCS string (after the `q`).
    pub fn put(&mut self, b: u8) {
        if self.mode != Mode::Data {
            match b {
                b'0'..=b'9' => {
                    let d = (b - b'0') as u32;
                    self.num = Some(self.num.unwrap_or(0).saturating_mul(10).saturating_add(d).min(1 << 24));
                    return;
                }
                b';' if self.mode != Mode::Repeat => {
                    let n = self.num.take().unwrap_or(0);
                    if self.params.len() < MAX_PARAMS {
                        self.params.push(n);
                    }
                    return;
                }
                _ => self.end_params(),
            }
        }
        match b {
            b'"' => self.mode = Mode::Raster,
            b'#' => self.mode = Mode::Color,
            b'!' => self.mode = Mode::Repeat,
            b'$' => self.x = 0,
            b'-' => {
                self.x = 0;
                self.band += 1;
            }
            0x3F..=0x7E => {
                let n = std::mem::replace(&mut self.repeat, 1);
                self.paint(b - 0x3F, n);
            }
            _ => {}
        }
    }

    /// Finishes decoding. `None` if no pixel was painted and no raster size was given.
    pub fn finish(mut self) -> Option<Image> {
        if self.mode != Mode::Data {
            self.end_params();
        }
        let painted_h = self.rows.len();
        let w = self.max_x.max(self.min_w);
        let h = painted_h.max(self.min_h);
        if w == 0 || h == 0 || w > self.max_side || h > self.max_side || w.saturating_mul(h) > self.max_pixels {
            return None;
        }
        let mut rgba = vec![0u8; w * h * 4];
        for (y, row) in self.rows.iter().enumerate().take(h) {
            for (x, &c) in row.iter().enumerate().take(w) {
                if c != 0 {
                    let i = (y * w + x) * 4;
                    rgba[i..i + 4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
                }
            }
        }
        Some(Image { width: w as u32, height: h as u32, rgba })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(s: &str) -> Option<Image> {
        let mut d = SixelDecoder::new(0, 1000, 1_000_000);
        s.bytes().for_each(|b| d.put(b));
        d.finish()
    }

    #[test]
    fn pixels_et_palette() {
        // RGB red, one column of 6 bits = 6 pixels, then repetition ×3 of bit 1 in green
        let i = decode("#1;2;100;0;0#1~#2;2;0;100;0#2!3@").unwrap();
        assert_eq!((i.width, i.height), (4, 6));
        assert_eq!(i.pixel(0, 5), [255, 0, 0, 255]);
        assert_eq!(i.pixel(1, 0), [0, 255, 0, 255]);
        assert_eq!(i.pixel(3, 0), [0, 255, 0, 255]);
        assert_eq!(i.pixel(1, 1), [0, 0, 0, 0], "unpainted = transparent");
    }

    #[test]
    fn bandes_retour_chariot_et_raster() {
        let i = decode("\"1;1;5;12#2;2;100;100;100@$A-N").unwrap();
        assert_eq!((i.width, i.height), (5, 12));
        assert_eq!(i.pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(i.pixel(0, 1), [255, 255, 255, 255]);
        assert_eq!(i.pixel(0, 7), [255, 255, 255, 255]);
        let j = decode("#0@-@-@").unwrap();
        assert_eq!(j.height, 18);
    }

    #[test]
    fn hls_et_palette_par_defaut() {
        // HLS : H=120 (rouge DEC), L=50, S=100
        let i = decode("#3;1;120;50;100#3@").unwrap();
        let p = i.pixel(0, 0);
        assert!(p[0] > 250 && p[1] < 5 && p[2] < 5, "{p:?}");
        // default register 15: 80% gray
        let g = decode("#15@").unwrap().pixel(0, 0);
        assert_eq!(g, [204, 204, 204, 255]);
    }

    #[test]
    fn limites_et_vide() {
        assert!(decode("").is_none());
        assert!(decode("#1;2;1;2").is_none());
        let mut d = SixelDecoder::new(0, 10, 100);
        "!999@".bytes().for_each(|b| d.put(b));
        assert!(d.finish().unwrap().width <= 10);
        let mut d = SixelDecoder::new(0, 1000, 600);
        "!100@-!100@-!100@".bytes().for_each(|b| d.put(b));
        assert!(!matches!(d.finish(), Some(i) if (i.width * i.height) as usize > 600));
    }
}
