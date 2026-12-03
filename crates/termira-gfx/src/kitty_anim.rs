//! Kitty graphics protocol: animations (`a=f` frames, `a=a` control, `a=c` composition).
//!
//! Error messages follow those of Ghostty (graphics_exec.zig, MIT).

// [termira] File taken from the Ghostty project (https://github.com/ghostty-org/ghostty), rewritten in Rust
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// Original license: MIT (see third_party/ and VENDORED.md)
// Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors
// Modifications for termira: partial port (frame composition and state), timer driven by the caller.

use std::sync::Arc;

use crate::image::{blend_over, Image};
use crate::kitty_cmd::Command;
use crate::store::{Frame, StoredImage};

/// Default delay when no `z=` was given.
pub const DEFAULT_GAP_MS: i32 = 40;

/// Playback state of an animation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimState {
    /// 1 stopped, 2 waiting for frames (loading), 3 playing.
    pub state: u8,
    /// Index (0 = root) of the displayed frame.
    pub current: usize,
    /// Requested loops (`v=`): 0 or 1 infinite, n > 1: n - 1 loops.
    pub loops: u32,
    pub(crate) done: u32,
    /// Instant (ms) at which to move to the next frame.
    pub(crate) next_at: Option<u64>,
}

impl Default for AnimState {
    fn default() -> Self {
        AnimState { state: 1, current: 0, loops: 0, done: 0, next_at: None }
    }
}

/// Copies a rectangle from `src` to `dst` (RGBA, widths `sw`/`dw`), with or without alpha blending.
#[allow(clippy::too_many_arguments)]
fn blit(dst: &mut [u8], dw: u32, src: &[u8], sw: u32, sx: u32, sy: u32, dx: u32, dy: u32, w: u32, h: u32, blend: bool) {
    for row in 0..h as usize {
        for col in 0..w as usize {
            let si = ((sy as usize + row) * sw as usize + sx as usize + col) * 4;
            let di = ((dy as usize + row) * dw as usize + dx as usize + col) * 4;
            let s = [src[si], src[si + 1], src[si + 2], src[si + 3]];
            let out = if blend { blend_over([dst[di], dst[di + 1], dst[di + 2], dst[di + 3]], s) } else { s };
            dst[di..di + 4].copy_from_slice(&out);
        }
    }
}

/// Extra bytes that `a=f` will add (to reserve space before composing).
pub fn frame_cost(img: &StoredImage, cmd: &Command) -> usize {
    if cmd.u32(b'r') == 0 {
        img.width as usize * img.height as usize * 4
    } else {
        0
    }
}

/// `a=f`: composes `data` (a rectangle) into a new or existing frame.
pub fn add_frame(img: &mut StoredImage, cmd: &Command, data: &Image, max_frames: usize) -> Result<(), &'static str> {
    let (x, y) = (cmd.u32(b'x'), cmd.u32(b'y'));
    if exceeds(x, data.width, img.width) || exceeds(y, data.height, img.height) {
        return Err("EINVAL: frame dimensions exceed image");
    }
    let edit = cmd.u32(b'r') as usize;
    let base = cmd.u32(b'c') as usize;
    let (index, mut pixels) = if edit == 0 {
        if img.frames.len() >= max_frames {
            return Err("ENOSPC: animation frame storage full");
        }
        let px = if base == 0 {
            let bg = cmd.u32(b'Y');
            let c = [(bg >> 24) as u8, (bg >> 16) as u8, (bg >> 8) as u8, bg as u8];
            c.iter().copied().cycle().take(img.width as usize * img.height as usize * 4).collect()
        } else {
            img.frames.get(base - 1).ok_or("EINVAL: base frame not found")?.rgba.to_vec()
        };
        (img.frames.len(), px)
    } else {
        (edit - 1, img.frames.get(edit - 1).ok_or("ENOENT: frame not found")?.rgba.to_vec())
    };
    // X=1: replacement; otherwise alpha blending.
    blit(&mut pixels, img.width, &data.rgba, data.width, 0, 0, x, y, data.width, data.height, cmd.u32(b'X') != 1);
    // z=0 is equivalent to z absent; without z a new frame has 40 ms (Kitty documentation, “Animation”).
    let z = cmd.i32(b'z');
    let gap = if z != 0 { z } else { DEFAULT_GAP_MS };
    let frame = Frame { rgba: Arc::new(pixels), gap_ms: gap };
    if index == img.frames.len() {
        img.frames.push(frame);
    } else {
        let old_gap = img.frames[index].gap_ms;
        img.frames[index] = Frame { gap_ms: if z != 0 { gap } else { old_gap }, ..frame };
    }
    Ok(())
}

fn exceeds(a: u32, b: u32, bound: u32) -> bool {
    !matches!(a.checked_add(b), Some(s) if s <= bound)
}

/// `a=a`: animation control.
pub fn control(img: &mut StoredImage, cmd: &Command, now_ms: u64) -> Result<(), &'static str> {
    let r = cmd.u32(b'r') as usize;
    if r != 0 {
        if r > img.frames.len() {
            return Err("ENOENT: frame not found");
        }
        if cmd.i32(b'z') != 0 {
            img.frames[r - 1].gap_ms = cmd.i32(b'z');
        }
    }
    let c = cmd.u32(b'c') as usize;
    if c != 0 {
        if c > img.frames.len() {
            return Err("ENOENT: frame not found");
        }
        img.anim.current = c - 1;
        img.anim.next_at = None;
    }
    // v=0 is ignored (Kitty documentation).
    if cmd.u32(b'v') != 0 {
        img.anim.loops = cmd.u32(b'v');
    }
    if cmd.has(b's') {
        match cmd.u32(b's') {
            1 => {
                img.anim.state = 1;
                img.anim.done = 0; // stopping resets the loop counter
                img.anim.next_at = None;
            }
            2 => img.anim.state = 2,
            3 => {
                img.anim.state = 3;
                img.anim.done = 0;
                schedule(img, now_ms);
            }
            _ => return Err("EINVAL: invalid animation state"),
        }
    }
    Ok(())
}

fn schedule(img: &mut StoredImage, now_ms: u64) {
    let gap = img.frames[img.anim.current.min(img.frames.len() - 1)].gap_ms;
    // Zero gap for the root: unspecified by the documentation, 40 ms is used.
    // Negative gap: frame with no pause (skipped immediately).
    let gap = if gap == 0 { DEFAULT_GAP_MS } else { gap.max(0) };
    img.anim.next_at = Some(now_ms + gap as u64);
}

/// Lag past which a deadline is considered stale: the animation clock advances only on [`tick`] calls, so an animation
/// command received after a long pause has a deadline computed from an old time. It then restarts from now instead of
/// catching up (otherwise the animation would skip frames at startup).
pub const MAX_LAG_MS: u64 = 2000;

/// Advances the animation up to `now_ms`. Returns `true` if the displayed frame changed.
pub fn tick(img: &mut StoredImage, now_ms: u64) -> bool {
    if img.anim.state != 3 || img.frames.len() < 2 {
        return false;
    }
    let mut changed = false;
    for _ in 0..img.frames.len() * 2 {
        match img.anim.next_at {
            None => schedule(img, now_ms),
            Some(t) if now_ms.saturating_sub(t) > MAX_LAG_MS => schedule(img, now_ms),
            Some(t) if t <= now_ms => {
                let next = img.anim.current + 1;
                if next >= img.frames.len() {
                    img.anim.done += 1;
                    if img.anim.loops > 1 && img.anim.done >= img.anim.loops - 1 {
                        img.anim.state = 1;
                        img.anim.next_at = None;
                        return changed;
                    }
                    img.anim.current = 0;
                } else {
                    img.anim.current = next;
                }
                changed = true;
                let t0 = t;
                schedule(img, t0);
            }
            Some(_) => break,
        }
    }
    changed
}

/// Next instant (ms) at which [`tick`] will change something, if there is one.
pub fn next_deadline(img: &StoredImage) -> Option<u64> {
    if img.anim.state == 3 && img.frames.len() > 1 { img.anim.next_at } else { None }
}

/// `a=c`: copies a rectangle from one frame to another.
pub fn compose(img: &mut StoredImage, cmd: &Command) -> Result<(), &'static str> {
    let (src_n, dst_n) = (cmd.u32(b'r') as usize, cmd.u32(b'c') as usize);
    let src_i = src_n.checked_sub(1).filter(|&i| i < img.frames.len()).ok_or("ENOENT: source frame not found")?;
    let dst_i = dst_n.checked_sub(1).filter(|&i| i < img.frames.len()).ok_or("ENOENT: destination frame not found")?;
    let (sx, sy, dx, dy) = (cmd.u32(b'X'), cmd.u32(b'Y'), cmd.u32(b'x'), cmd.u32(b'y'));
    let w = if cmd.has(b'w') { cmd.u32(b'w') } else { img.width.saturating_sub(sx) };
    let h = if cmd.has(b'h') { cmd.u32(b'h') } else { img.height.saturating_sub(sy) };
    let fits = |ox: u32, oy: u32| ox.checked_add(w).is_some_and(|e| e <= img.width) && oy.checked_add(h).is_some_and(|e| e <= img.height);
    if !fits(dx, dy) {
        return Err("EINVAL: destination rectangle out of bounds");
    }
    if !fits(sx, sy) {
        return Err("EINVAL: source rectangle out of bounds");
    }
    if src_i == dst_i && sx < dx + w && dx < sx + w && sy < dy + h && dy < sy + h {
        return Err("EINVAL: source and destination rectangles overlap");
    }
    let src = img.frames[src_i].rgba.clone();
    let dst = Arc::make_mut(&mut img.frames[dst_i].rgba);
    blit(dst, img.width, &src, img.width, sx, sy, dx, dy, w, h, cmd.u32(b'C') != 1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(s: &str) -> Command {
        Command::parse(s.as_bytes()).unwrap()
    }

    fn base() -> StoredImage {
        StoredImage::new(1, 0, Image { width: 2, height: 2, rgba: vec![255; 16] })
    }

    #[test]
    fn ajout_et_edition_de_cadre() {
        let mut s = base();
        let patch = Image { width: 1, height: 1, rgba: vec![1, 2, 3, 255] };
        add_frame(&mut s, &cmd("a=f,x=1,y=1,c=1,z=100"), &patch, 8).unwrap();
        assert_eq!(s.frames.len(), 2);
        assert_eq!(s.frames[1].gap_ms, 100);
        assert_eq!(&s.frames[1].rgba[12..16], &[1, 2, 3, 255]);
        assert_eq!(&s.frames[0].rgba[12..16], &[255; 4]);
        add_frame(&mut s, &cmd("a=f,r=2,X=1"), &patch, 8).unwrap();
        assert_eq!(&s.frames[1].rgba[0..4], &[1, 2, 3, 255]);
        assert_eq!(s.frames[1].gap_ms, 100);
        assert_eq!(add_frame(&mut s, &cmd("x=2"), &patch, 8), Err("EINVAL: frame dimensions exceed image"));
        assert_eq!(add_frame(&mut s, &cmd("c=9"), &patch, 8), Err("EINVAL: base frame not found"));
        assert_eq!(add_frame(&mut s, &cmd("a=f"), &patch, 2), Err("ENOSPC: animation frame storage full"));
    }

    #[test]
    fn lecture_boucles() {
        let mut s = base();
        let p = Image { width: 1, height: 1, rgba: vec![0, 0, 0, 255] };
        add_frame(&mut s, &cmd("z=10"), &p, 8).unwrap();
        control(&mut s, &cmd("a=a,s=3,v=2,r=1,z=10"), 0).unwrap();
        assert_eq!(next_deadline(&s), Some(10));
        assert!(!tick(&mut s, 5));
        assert!(tick(&mut s, 10));
        assert_eq!(s.anim.current, 1);
        let _ = tick(&mut s, 20);
        assert_eq!(s.anim.state, 1, "v=2: a single loop");
        assert!(control(&mut s, &cmd("a=a,r=9"), 0).is_err());
        assert!(control(&mut s, &cmd("a=a,s=9"), 0).is_err());
    }

    #[test]
    fn echeance_perimee_repart_de_maintenant_au_lieu_de_rattraper() {
        let mut s = base();
        let p = Image { width: 1, height: 1, rgba: vec![0, 0, 0, 255] };
        add_frame(&mut s, &cmd("z=100"), &p, 8).unwrap();
        // The command arrives on a stale clock (0) while it is already 60 000 ms at the first tick.
        control(&mut s, &cmd("a=a,s=3,v=1,r=1,z=100"), 0).unwrap();
        assert!(!tick(&mut s, 60_000), "no catch-up: the current frame does not change on the first tick");
        assert_eq!(s.anim.current, 0);
        assert_eq!(next_deadline(&s), Some(60_100), "the deadline restarts from now");
        assert!(tick(&mut s, 60_100));
        assert_eq!(s.anim.current, 1);
        // A small lag (≤ MAX_LAG_MS) is caught up normally, frame by frame.
        assert!(tick(&mut s, 60_200));
        assert_eq!(s.anim.current, 0, "two frames looping: back to the first");
    }

    #[test]
    fn composition() {
        let mut s = base();
        let p = Image { width: 2, height: 2, rgba: [7, 7, 7, 255].repeat(4) };
        add_frame(&mut s, &cmd("c=1"), &p, 8).unwrap();
        compose(&mut s, &cmd("r=2,c=1,w=1,h=1,x=1,y=1,C=1")).unwrap();
        assert_eq!(&s.frames[0].rgba[12..16], &[7, 7, 7, 255]);
        assert_eq!(compose(&mut s, &cmd("r=9,c=1")), Err("ENOENT: source frame not found"));
        assert_eq!(compose(&mut s, &cmd("r=1,c=9")), Err("ENOENT: destination frame not found"));
        assert_eq!(compose(&mut s, &cmd("r=1,c=1,x=1")), Err("EINVAL: destination rectangle out of bounds"));
        assert_eq!(compose(&mut s, &cmd("r=1,c=1,w=2,h=2")), Err("EINVAL: source and destination rectangles overlap"));
    }
}
