//! Image storage with memory quotas and eviction (LRU, images without a placement first).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::image::{GfxError, Image};
use crate::kitty_anim::AnimState;

/// Resource limits, all applied before allocation.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Total pixel memory retained (default 320 MiB, like Kitty).
    pub max_total_bytes: usize,
    /// Maximum size of one image (one frame).
    pub max_image_bytes: usize,
    /// Maximum side in pixels.
    pub max_side: u32,
    /// Maximum number of animation frames per image.
    pub max_frames: usize,
    /// Maximum size of an accumulated APC / OSC / DCS sequence.
    pub max_payload_bytes: usize,
    /// Allows file transmissions (`t=f`, `t=t`) and shared memory (`t=s`).
    pub allow_files: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_total_bytes: 320 << 20,
            max_image_bytes: 128 << 20,
            max_side: 10_000,
            max_frames: 256,
            max_payload_bytes: 96 << 20,
            allow_files: true,
        }
    }
}

/// A frame: shared RGBA pixels (the renderer may keep them after eviction) and a delay.
#[derive(Debug, Clone)]
pub struct Frame {
    pub rgba: Arc<Vec<u8>>,
    /// Delay before the next frame in milliseconds (≥ 0; negative = “gap” frame ignored).
    pub gap_ms: i32,
}

/// Stored image. Frame 0 is the root image.
#[derive(Debug, Clone)]
pub struct StoredImage {
    pub id: u32,
    /// Image number (`I=`), 0 if absent.
    pub number: u32,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<Frame>,
    pub anim: AnimState,
    /// Id assigned by the terminal (no reply is sent).
    pub implicit_id: bool,
    pub(crate) seq: u64,
    pub(crate) used: u64,
}

impl StoredImage {
    pub fn new(id: u32, number: u32, img: Image) -> StoredImage {
        StoredImage {
            id,
            number,
            width: img.width,
            height: img.height,
            frames: vec![Frame { rgba: Arc::new(img.rgba), gap_ms: 0 }],
            anim: AnimState::default(),
            implicit_id: false,
            seq: 0,
            used: 0,
        }
    }

    /// Memory occupied by all frames.
    pub fn bytes(&self) -> usize {
        self.frames.iter().map(|f| f.rgba.len()).sum()
    }

    /// Pixels of the frame to display (current animation frame).
    pub fn current_rgba(&self) -> &Arc<Vec<u8>> {
        &self.frames[self.anim.current.min(self.frames.len() - 1)].rgba
    }
}

/// Image table.
#[derive(Debug)]
pub struct ImageStore {
    images: BTreeMap<u32, StoredImage>,
    total: usize,
    clock: u64,
    next_auto: u32,
    pub limits: Limits,
}

const AUTO_BASE: u32 = 0x8000_0000;

impl ImageStore {
    pub fn new(limits: Limits) -> Self {
        ImageStore { images: BTreeMap::new(), total: 0, clock: 0, next_auto: AUTO_BASE, limits }
    }

    pub fn total_bytes(&self) -> usize {
        self.total
    }
    pub fn len(&self) -> usize {
        self.images.len()
    }
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }
    pub fn ids(&self) -> Vec<u32> {
        self.images.keys().copied().collect()
    }

    /// New id assigned by the terminal (never already used).
    pub fn alloc_id(&mut self) -> u32 {
        loop {
            let id = self.next_auto;
            self.next_auto = if self.next_auto == u32::MAX { AUTO_BASE } else { self.next_auto + 1 };
            if !self.images.contains_key(&id) {
                return id;
            }
        }
    }

    pub fn get(&self, id: u32) -> Option<&StoredImage> {
        self.images.get(&id)
    }

    /// Mutable access; the caller is responsible for calling [`ImageStore::recount`] if the size changes.
    pub fn get_mut(&mut self, id: u32) -> Option<&mut StoredImage> {
        self.images.get_mut(&id)
    }

    /// Most recently transmitted image bearing this number.
    pub fn by_number(&self, number: u32) -> Option<&StoredImage> {
        if number == 0 {
            return None;
        }
        self.images.values().filter(|i| i.number == number).max_by_key(|i| i.seq)
    }

    /// Marks the image as used (display), for eviction.
    pub fn touch(&mut self, id: u32) {
        self.clock += 1;
        let c = self.clock;
        if let Some(i) = self.images.get_mut(&id) {
            i.used = c;
        }
    }

    pub fn recount(&mut self) {
        self.total = self.images.values().map(StoredImage::bytes).sum();
    }

    /// Frees room for `need` bytes by evicting images without a placement first,
    /// least recently used first. `keep` is never evicted.
    /// Returns the evicted ids.
    pub fn make_room(&mut self, need: usize, in_use: &dyn Fn(u32) -> bool, keep: u32) -> Result<Vec<u32>, GfxError> {
        let mut evicted = Vec::new();
        if need > self.limits.max_total_bytes {
            return Err(GfxError::TooLarge);
        }
        while self.total + need > self.limits.max_total_bytes {
            let victim = self
                .images
                .values()
                .filter(|i| i.id != keep)
                .min_by_key(|i| (in_use(i.id), i.used, i.seq))
                .map(|i| i.id);
            match victim {
                Some(v) => {
                    self.remove(v);
                    evicted.push(v);
                }
                None => return Err(GfxError::TooLarge),
            }
        }
        Ok(evicted)
    }

    /// Inserts (or replaces) an image after making room. Returns the evicted images.
    pub fn insert(&mut self, mut img: StoredImage, in_use: &dyn Fn(u32) -> bool) -> Result<Vec<u32>, GfxError> {
        if img.width > self.limits.max_side || img.height > self.limits.max_side || img.bytes() > self.limits.max_image_bytes {
            return Err(GfxError::TooLarge);
        }
        let id = img.id;
        self.remove(id);
        let evicted = self.make_room(img.bytes(), in_use, id)?;
        self.clock += 1;
        img.seq = self.clock;
        img.used = self.clock;
        self.total += img.bytes();
        self.images.insert(id, img);
        Ok(evicted)
    }

    pub fn remove(&mut self, id: u32) -> Option<StoredImage> {
        let r = self.images.remove(&id);
        if let Some(i) = &r {
            self.total = self.total.saturating_sub(i.bytes());
        }
        r
    }

    pub fn clear(&mut self) {
        self.images.clear();
        self.total = 0;
    }

    pub fn iter(&self) -> impl Iterator<Item = &StoredImage> {
        self.images.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(id: u32, px: u32) -> StoredImage {
        StoredImage::new(id, 0, Image { width: px, height: 1, rgba: vec![0; px as usize * 4] })
    }

    #[test]
    fn eviction_lru_et_protection() {
        let mut s = ImageStore::new(Limits { max_total_bytes: 100, ..Limits::default() });
        let none = |_| false;
        s.insert(img(1, 10), &none).unwrap(); // 40 bytes
        s.insert(img(2, 10), &none).unwrap();
        s.touch(1);
        let ev = s.insert(img(3, 10), &none).unwrap();
        assert_eq!(ev, vec![2]);
        // image 1 is in use: it survives, 3 goes
        let used = |i| i == 1;
        let ev = s.insert(img(4, 10), &used).unwrap();
        assert_eq!(ev, vec![3]);
        assert!(s.get(1).is_some() && s.total_bytes() == 80);
        assert_eq!(s.insert(img(5, 30), &none), Err(GfxError::TooLarge));
    }

    #[test]
    fn remplacement_et_numero() {
        let mut s = ImageStore::new(Limits::default());
        let mut a = img(7, 2);
        a.number = 5;
        s.insert(a, &|_| false).unwrap();
        s.insert(img(7, 4), &|_| false).unwrap();
        assert_eq!(s.total_bytes(), 16);
        assert!(s.by_number(5).is_none());
        let mut b = img(8, 1);
        b.number = 5;
        s.insert(b, &|_| false).unwrap();
        assert_eq!(s.by_number(5).unwrap().id, 8);
        assert!(s.alloc_id() >= 0x8000_0000);
    }
}
