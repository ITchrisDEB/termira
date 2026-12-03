//! Procedurally drawn glyphs for box drawing, block elements, braille and powerline separators.
//! Drawing them ourselves keeps lines gap-free and aligned whatever the font does.

/// Coverage bitmap (0..=255), `w * h`, or `None` if the character is not handled here.
pub fn render(c: char, w: usize, h: usize) -> Option<Vec<u8>> {
    let u = c as u32;
    match u {
        0x2500..=0x257F => box_drawing(u, w, h),
        0x2580..=0x259F => block(u, w, h),
        0x2800..=0x28FF => Some(braille(u - 0x2800, w, h)),
        0xE0B0..=0xE0B3 => Some(powerline(u, w, h)),
        _ => None,
    }
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Canvas { w, h, px: vec![0; w * h] }
    }
    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, v: u8) {
        for y in y0.max(0)..y1.min(self.h as i32) {
            for x in x0.max(0)..x1.min(self.w as i32) {
                let p = &mut self.px[y as usize * self.w + x as usize];
                *p = (*p).max(v);
            }
        }
    }
}

/// (left, right, up, down): 0 none, 1 light, 2 heavy, 3 double.
fn lines(u: u32) -> Option<(u8, u8, u8, u8)> {
    Some(match u {
        0x2500 | 0x2504 | 0x2508 | 0x254C => (1, 1, 0, 0),
        0x2501 | 0x2505 | 0x2509 | 0x254D => (2, 2, 0, 0),
        0x2502 | 0x2506 | 0x250A | 0x254E => (0, 0, 1, 1),
        0x2503 | 0x2507 | 0x250B | 0x254F => (0, 0, 2, 2),
        0x250C => (0, 1, 0, 1), 0x250D => (0, 2, 0, 1), 0x250E => (0, 1, 0, 2), 0x250F => (0, 2, 0, 2),
        0x2510 => (1, 0, 0, 1), 0x2511 => (2, 0, 0, 1), 0x2512 => (1, 0, 0, 2), 0x2513 => (2, 0, 0, 2),
        0x2514 => (0, 1, 1, 0), 0x2515 => (0, 2, 1, 0), 0x2516 => (0, 1, 2, 0), 0x2517 => (0, 2, 2, 0),
        0x2518 => (1, 0, 1, 0), 0x2519 => (2, 0, 1, 0), 0x251A => (1, 0, 2, 0), 0x251B => (2, 0, 2, 0),
        0x251C => (0, 1, 1, 1), 0x251D => (0, 2, 1, 1), 0x251E => (0, 1, 2, 1), 0x251F => (0, 1, 1, 2),
        0x2520 => (0, 1, 2, 2), 0x2521 => (0, 2, 2, 1), 0x2522 => (0, 2, 1, 2), 0x2523 => (0, 2, 2, 2),
        0x2524 => (1, 0, 1, 1), 0x2525 => (2, 0, 1, 1), 0x2526 => (1, 0, 2, 1), 0x2527 => (1, 0, 1, 2),
        0x2528 => (1, 0, 2, 2), 0x2529 => (2, 0, 2, 1), 0x252A => (2, 0, 1, 2), 0x252B => (2, 0, 2, 2),
        0x252C => (1, 1, 0, 1), 0x252D => (2, 1, 0, 1), 0x252E => (1, 2, 0, 1), 0x252F => (2, 2, 0, 1),
        0x2530 => (1, 1, 0, 2), 0x2531 => (2, 1, 0, 2), 0x2532 => (1, 2, 0, 2), 0x2533 => (2, 2, 0, 2),
        0x2534 => (1, 1, 1, 0), 0x2535 => (2, 1, 1, 0), 0x2536 => (1, 2, 1, 0), 0x2537 => (2, 2, 1, 0),
        0x2538 => (1, 1, 2, 0), 0x2539 => (2, 1, 2, 0), 0x253A => (1, 2, 2, 0), 0x253B => (2, 2, 2, 0),
        0x253C => (1, 1, 1, 1), 0x253D => (2, 1, 1, 1), 0x253E => (1, 2, 1, 1), 0x253F => (2, 2, 1, 1),
        0x2540 => (1, 1, 2, 1), 0x2541 => (1, 1, 1, 2), 0x2542 => (1, 1, 2, 2), 0x2543 => (2, 1, 2, 1),
        0x2544 => (1, 2, 2, 1), 0x2545 => (2, 1, 1, 2), 0x2546 => (1, 2, 1, 2), 0x2547 => (2, 2, 2, 1),
        0x2548 => (2, 2, 1, 2), 0x2549 => (2, 1, 2, 2), 0x254A => (1, 2, 2, 2), 0x254B => (2, 2, 2, 2),
        0x2550 => (3, 3, 0, 0), 0x2551 => (0, 0, 3, 3),
        0x2552 => (0, 3, 0, 1), 0x2553 => (0, 1, 0, 3), 0x2554 => (0, 3, 0, 3),
        0x2555 => (3, 0, 0, 1), 0x2556 => (1, 0, 0, 3), 0x2557 => (3, 0, 0, 3),
        0x2558 => (0, 3, 1, 0), 0x2559 => (0, 1, 3, 0), 0x255A => (0, 3, 3, 0),
        0x255B => (3, 0, 1, 0), 0x255C => (1, 0, 3, 0), 0x255D => (3, 0, 3, 0),
        0x255E => (0, 3, 1, 1), 0x255F => (0, 1, 3, 3), 0x2560 => (0, 3, 3, 3),
        0x2561 => (3, 0, 1, 1), 0x2562 => (1, 0, 3, 3), 0x2563 => (3, 0, 3, 3),
        0x2564 => (3, 3, 0, 1), 0x2565 => (1, 1, 0, 3), 0x2566 => (3, 3, 0, 3),
        0x2567 => (3, 3, 1, 0), 0x2568 => (1, 1, 3, 0), 0x2569 => (3, 3, 3, 0),
        0x256A => (3, 3, 1, 1), 0x256B => (1, 1, 3, 3), 0x256C => (3, 3, 3, 3),
        0x256D => (0, 1, 0, 1), 0x256E => (1, 0, 0, 1), 0x256F => (1, 0, 1, 0), 0x2570 => (0, 1, 1, 0),
        0x2574 => (1, 0, 0, 0), 0x2575 => (0, 0, 1, 0), 0x2576 => (0, 1, 0, 0), 0x2577 => (0, 0, 0, 1),
        0x2578 => (2, 0, 0, 0), 0x2579 => (0, 0, 2, 0), 0x257A => (0, 2, 0, 0), 0x257B => (0, 0, 0, 2),
        0x257C => (1, 2, 0, 0), 0x257D => (0, 0, 1, 2), 0x257E => (2, 1, 0, 0), 0x257F => (0, 0, 2, 1),
        _ => return None,
    })
}

fn box_drawing(u: u32, w: usize, h: usize) -> Option<Vec<u8>> {
    let mut cv = Canvas::new(w, h);
    if (0x2571..=0x2573).contains(&u) {
        // Diagonals.
        for y in 0..h {
            let x_fwd = ((h - 1 - y) * (w - 1)) / (h - 1).max(1); // ╱
            let x_back = (y * (w - 1)) / (h - 1).max(1); // ╲
            for t in 0..2 {
                if u == 0x2571 || u == 0x2573 {
                    cv.rect((x_fwd + t) as i32, y as i32, (x_fwd + t) as i32 + 1, y as i32 + 1, 255);
                }
                if u == 0x2572 || u == 0x2573 {
                    cv.rect((x_back + t) as i32, y as i32, (x_back + t) as i32 + 1, y as i32 + 1, 255);
                }
            }
        }
        return Some(cv.px);
    }
    let (l, r, up, d) = lines(u)?;
    let light = ((h as f32 / 14.0).round() as i32).max(1);
    let thick = |wt: u8| match wt {
        1 => light,
        2 => light * 3,
        _ => light,
    };
    let (cx, cy) = (w as i32 / 2, h as i32 / 2);
    let (wi, hi) = (w as i32, h as i32);
    // Half thickness used to fill the joint.
    let ext_h = [l, r, 0, 0].iter().map(|x| thick(*x)).max().unwrap_or(light);
    let ext_v = [up, d].iter().map(|x| thick(*x)).max().unwrap_or(light);
    let vert_t = |a: u8, b: u8| if a == 3 || b == 3 { light * 3 } else { thick(a.max(b)) };
    let _ = (ext_h, ext_v);
    // Horizontal arms.
    for (wt, left) in [(l, true), (r, false)] {
        if wt == 0 {
            continue;
        }
        // Joint reaches over the vertical stroke thickness.
        let vt = if up != 0 || d != 0 { vert_t(up, d) } else { 0 };
        let (x0, x1) = if left { (0, cx + (vt + 1) / 2) } else { (cx - vt / 2, wi) };
        if wt == 3 {
            let gap = light * 2;
            cv.rect(x0, cy - gap / 2 - light + 1, x1, cy - gap / 2 + 1, 255);
            cv.rect(x0, cy + gap / 2, x1, cy + gap / 2 + light, 255);
        } else {
            let t = thick(wt);
            cv.rect(x0, cy - t / 2, x1, cy - t / 2 + t, 255);
        }
    }
    for (wt, upward) in [(up, true), (d, false)] {
        if wt == 0 {
            continue;
        }
        let ht = if l != 0 || r != 0 { vert_t(l, r) } else { 0 };
        let (y0, y1) = if upward { (0, cy + (ht + 1) / 2) } else { (cy - ht / 2, hi) };
        if wt == 3 {
            let gap = light * 2;
            cv.rect(cx - gap / 2 - light + 1, y0, cx - gap / 2 + 1, y1, 255);
            cv.rect(cx + gap / 2, y0, cx + gap / 2 + light, y1, 255);
        } else {
            let t = thick(wt);
            cv.rect(cx - t / 2, y0, cx - t / 2 + t, y1, 255);
        }
    }
    Some(cv.px)
}

fn block(u: u32, w: usize, h: usize) -> Option<Vec<u8>> {
    let mut cv = Canvas::new(w, h);
    let (wi, hi) = (w as i32, h as i32);
    let eighth_h = |n: i32| (hi * n + 4) / 8;
    let eighth_w = |n: i32| (wi * n + 4) / 8;
    match u {
        0x2580 => cv.rect(0, 0, wi, hi / 2, 255),
        0x2581..=0x2588 => cv.rect(0, hi - eighth_h((u - 0x2580) as i32), wi, hi, 255),
        0x2589..=0x258F => cv.rect(0, 0, eighth_w(8 - (u - 0x2588) as i32), hi, 255),
        0x2590 => cv.rect(wi / 2, 0, wi, hi, 255),
        0x2591 => cv.rect(0, 0, wi, hi, 64),
        0x2592 => cv.rect(0, 0, wi, hi, 128),
        0x2593 => cv.rect(0, 0, wi, hi, 192),
        0x2594 => cv.rect(0, 0, wi, eighth_h(1).max(1), 255),
        0x2595 => cv.rect(wi - eighth_w(1).max(1), 0, wi, hi, 255),
        0x2596..=0x259F => {
            // bit order: UL, UR, LL, LR
            let q = match u {
                0x2596 => 0b0010,
                0x2597 => 0b0001,
                0x2598 => 0b1000,
                0x2599 => 0b1011,
                0x259A => 0b1001,
                0x259B => 0b1110,
                0x259C => 0b1101,
                0x259D => 0b0100,
                0x259E => 0b0110,
                _ => 0b0111,
            };
            let (mx, my) = (wi / 2, hi / 2);
            if q & 0b1000 != 0 {
                cv.rect(0, 0, mx, my, 255);
            }
            if q & 0b0100 != 0 {
                cv.rect(mx, 0, wi, my, 255);
            }
            if q & 0b0010 != 0 {
                cv.rect(0, my, mx, hi, 255);
            }
            if q & 0b0001 != 0 {
                cv.rect(mx, my, wi, hi, 255);
            }
        }
        _ => return None,
    }
    Some(cv.px)
}

fn braille(bits: u32, w: usize, h: usize) -> Vec<u8> {
    let mut cv = Canvas::new(w, h);
    let (wi, hi) = (w as i32, h as i32);
    let dot_w = (wi / 4).max(1);
    let dot_h = (hi / 8).max(1);
    // (bit, column, row)
    for (bit, col, row) in [(0, 0, 0), (1, 0, 1), (2, 0, 2), (3, 1, 0), (4, 1, 1), (5, 1, 2), (6, 0, 3), (7, 1, 3)] {
        if bits & (1 << bit) != 0 {
            let x = wi * (2 * col + 1) / 4 - dot_w / 2;
            let y = hi * (2 * row + 1) / 8 - dot_h / 2;
            cv.rect(x, y, x + dot_w, y + dot_h, 255);
        }
    }
    cv.px
}

fn powerline(u: u32, w: usize, h: usize) -> Vec<u8> {
    let mut cv = Canvas::new(w, h);
    let hi = h as i32;
    for y in 0..hi {
        // distance from the vertical middle -> horizontal extent of the triangle
        let t = 1.0 - ((y as f32 + 0.5) - hi as f32 / 2.0).abs() / (hi as f32 / 2.0);
        let x = (t * w as f32).round() as i32;
        match u {
            0xE0B0 => cv.rect(0, y, x, y + 1, 255),
            0xE0B2 => cv.rect(w as i32 - x, y, w as i32, y + 1, 255),
            0xE0B1 => cv.rect((x - 2).max(0), y, x, y + 1, 255),
            _ => cv.rect(w as i32 - x, y, (w as i32 - x + 2).min(w as i32), y + 1, 255),
        }
    }
    cv.px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_block_and_halves() {
        let b = render('█', 8, 16).unwrap();
        assert!(b.iter().all(|p| *p == 255));
        let top = render('▀', 8, 16).unwrap();
        assert_eq!(top[0], 255);
        assert_eq!(top[15 * 8], 0);
    }

    #[test]
    fn horizontal_line_is_continuous_and_centred() {
        let b = render('─', 9, 18).unwrap();
        let row = (0..18).find(|y| b[y * 9] == 255).unwrap();
        assert!((7..=10).contains(&row));
        assert!((0..9).all(|x| b[row * 9 + x] == 255));
        assert_eq!(b[0], 0);
    }

    #[test]
    fn corner_and_cross_cover_centre() {
        for c in ['┌', '┼', '╋', '┃'] {
            let b = render(c, 9, 18).unwrap();
            assert_eq!(b[9 * 9 + 4], 255, "{c}");
        }
    }

    #[test]
    fn braille_dots() {
        assert!(render('\u{2800}', 8, 16).unwrap().iter().all(|p| *p == 0));
        assert!(render('\u{28FF}', 8, 16).unwrap().contains(&255));
    }

    #[test]
    fn unknown_is_none() {
        assert!(render('a', 8, 16).is_none());
        for u in 0x2500u32..=0x257F {
            assert!(render(char::from_u32(u).unwrap(), 8, 16).is_some(), "{u:x}");
        }
    }
}
