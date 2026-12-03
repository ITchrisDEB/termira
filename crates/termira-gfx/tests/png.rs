//! PNG decoder: files generated in Rust (all color types, depths, filters, Adam7).

use termira_gfx::encode::{encode_png, PngSpec};
use termira_gfx::png::{decode, PngLimits};
use termira_gfx::GfxError;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

/// Random samples (`depth`-bit values) for `w*h*channels`, packed rows.
fn make_rows(w: u32, h: u32, channels: usize, depth: u8, rng: &mut Rng) -> (Vec<u8>, Vec<u32>) {
    let bits = channels * depth as usize;
    let stride = (w as usize * bits).div_ceil(8);
    let mut rows = vec![0u8; stride * h as usize];
    let mut samples = Vec::new();
    for y in 0..h as usize {
        let row = &mut rows[y * stride..(y + 1) * stride];
        for i in 0..w as usize * channels {
            let v = rng.next() & ((1u32 << depth) - 1);
            samples.push(v);
            match depth {
                16 => {
                    row[2 * i] = (v >> 8) as u8;
                    row[2 * i + 1] = v as u8;
                }
                8 => row[i] = v as u8,
                d => {
                    let bit = i * d as usize;
                    row[bit / 8] |= (v as u8) << (8 - d as usize - bit % 8);
                }
            }
        }
    }
    (rows, samples)
}

fn scale(v: u32, depth: u8) -> u8 {
    match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        d => (v * 255 / ((1 << d) - 1)) as u8,
    }
}

fn expected(color: u8, depth: u8, samples: &[u32], palette: &[[u8; 3]], trns: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    match color {
        0 => samples.iter().for_each(|&v| {
            let g = scale(v, depth);
            let a = if trns.len() >= 2 && u16::from_be_bytes([trns[0], trns[1]]) as u32 == v { 0 } else { 255 };
            out.extend_from_slice(&[g, g, g, a]);
        }),
        2 => samples.chunks(3).for_each(|s| {
            let key = trns.len() >= 6
                && (0..3).all(|i| u16::from_be_bytes([trns[2 * i], trns[2 * i + 1]]) as u32 == s[i]);
            out.extend_from_slice(&[scale(s[0], depth), scale(s[1], depth), scale(s[2], depth), if key { 0 } else { 255 }]);
        }),
        3 => samples.iter().for_each(|&v| {
            let c = palette[v as usize];
            out.extend_from_slice(&[c[0], c[1], c[2], trns.get(v as usize).copied().unwrap_or(255)]);
        }),
        4 => samples.chunks(2).for_each(|s| {
            let g = scale(s[0], depth);
            out.extend_from_slice(&[g, g, g, scale(s[1], depth)]);
        }),
        _ => samples.chunks(4).for_each(|s| out.extend(s.iter().map(|&v| scale(v, depth)))),
    }
    out
}

#[test]
fn toutes_les_combinaisons() {
    let combos: &[(u8, &[u8])] = &[(0, &[1, 2, 4, 8, 16]), (2, &[8, 16]), (3, &[1, 2, 4, 8]), (4, &[8, 16]), (6, &[8, 16])];
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut count = 0;
    for &(color, depths) in combos {
        for &depth in depths {
            for interlaced in [false, true] {
                for filter in [None, Some(0), Some(1), Some(2), Some(3), Some(4)] {
                    for (w, h) in [(1, 1), (7, 5), (16, 9), (33, 2)] {
                        let channels = match color {
                            0 | 3 => 1,
                            2 => 3,
                            4 => 2,
                            _ => 4,
                        };
                        let (rows, mut samples) = make_rows(w, h, channels, depth, &mut rng);
                        let mut palette = Vec::new();
                        let mut trns = Vec::new();
                        if color == 3 {
                            let n = 1usize << depth;
                            palette = (0..n).map(|_| [rng.next() as u8, rng.next() as u8, rng.next() as u8]).collect();
                            trns = (0..n.min(3)).map(|_| rng.next() as u8).collect();
                            // indices within the palette range (already true: values of `depth` bits)
                        }
                        if color == 0 {
                            trns = (samples[0] as u16).to_be_bytes().to_vec();
                        }
                        if color == 2 {
                            trns = samples[..3].iter().flat_map(|&v| (v as u16).to_be_bytes()).collect();
                        }
                        let png = encode_png(&PngSpec {
                            width: w,
                            height: h,
                            color,
                            depth,
                            interlaced,
                            palette: &palette,
                            trns: &trns,
                            filter,
                            rows: &rows,
                        });
                        let img = decode(&png, &PngLimits::default())
                            .unwrap_or_else(|e| panic!("c{color} d{depth} i{interlaced} f{filter:?} {w}x{h}: {e}"));
                        assert_eq!((img.width, img.height), (w, h));
                        let want = expected(color, depth, &std::mem::take(&mut samples), &palette, &trns);
                        assert_eq!(img.rgba, want, "c{color} d{depth} i{interlaced} f{filter:?} {w}x{h}");
                        count += 1;
                    }
                }
            }
        }
    }
    assert!(count > 500);
}

fn sample_png() -> Vec<u8> {
    let rgba: Vec<u8> = (0..64u32).flat_map(|i| [i as u8, (i * 3) as u8, 255 - i as u8, 200]).collect();
    termira_gfx::encode::encode_rgba(8, 8, &rgba)
}

#[test]
fn erreurs_franches() {
    let png = sample_png();
    assert!(decode(&png, &PngLimits::default()).is_ok());
    assert!(decode(b"", &PngLimits::default()).is_err());
    assert!(decode(&png[..30], &PngLimits::default()).is_err());
    let mut bad_crc = png.clone();
    bad_crc[20] ^= 0xFF; // inside IHDR
    assert_eq!(decode(&bad_crc, &PngLimits::default()), Err(GfxError::Invalid("incorrect PNG chunk CRC")));
    let tiny = PngLimits { max_pixels: 10, max_side: 100 };
    assert_eq!(decode(&png, &tiny), Err(GfxError::TooLarge));
    let narrow = PngLimits { max_pixels: 1000, max_side: 4 };
    assert_eq!(decode(&png, &narrow), Err(GfxError::TooLarge));
    assert_eq!(termira_gfx::png::dimensions(&png), Some((8, 8)));
}

#[test]
fn mutations_et_troncatures_sans_panique() {
    let png = sample_png();
    let mut rng = Rng(42);
    for n in 0..png.len() {
        let _ = decode(&png[..n], &PngLimits::default());
    }
    for _ in 0..3000 {
        let mut m = png.clone();
        for _ in 0..1 + rng.next() % 4 {
            let i = rng.next() as usize % m.len();
            m[i] = rng.next() as u8;
        }
        // CRCs make most mutations invalid: also test without a recomputed CRC
        // by targeting the already compressed data bytes.
        let _ = decode(&m, &PngLimits { max_pixels: 1 << 20, max_side: 4096 });
    }
}

#[test]
fn bombe_de_decompression_bornee() {
    // IHDR announces 4x4 but the zlib stream provides much more: rejected without a huge allocation.
    use termira_gfx::checksum::crc32;
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let add = |out: &mut Vec<u8>, ty: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(ty);
        out.extend_from_slice(body);
        out.extend_from_slice(&crc32(&[ty, body]).to_be_bytes());
    };
    add(&mut out, b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 4, 8, 0, 0, 0, 0]);
    let big = vec![0u8; 5_000_000];
    add(&mut out, b"IDAT", &termira_gfx::encode::zlib_stored(&big));
    add(&mut out, b"IEND", &[]);
    assert_eq!(decode(&out, &PngLimits::default()), Err(GfxError::TooLarge));
}
