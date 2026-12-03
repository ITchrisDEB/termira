//! Decoded image (RGBA 8 bits, non-premultiplied alpha) and common errors.

use std::fmt;

/// Image decoding or processing error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GfxError {
    /// Inconsistent or malformed data.
    Invalid(&'static str),
    /// Incomplete data.
    Truncated,
    /// Dimensions or size beyond the configured limits.
    TooLarge,
    /// Valid but unsupported feature.
    Unsupported(&'static str),
}

impl fmt::Display for GfxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GfxError::Invalid(m) => write!(f, "invalid data: {m}"),
            GfxError::Truncated => f.write_str("truncated data"),
            GfxError::TooLarge => f.write_str("image too large"),
            GfxError::Unsupported(m) => write!(f, "unsupported: {m}"),
        }
    }
}

impl std::error::Error for GfxError {}

impl From<crate::inflate::InflateError> for GfxError {
    fn from(e: crate::inflate::InflateError) -> Self {
        use crate::inflate::InflateError::*;
        match e {
            Truncated => GfxError::Truncated,
            Invalid(m) => GfxError::Invalid(m),
            TooLarge => GfxError::TooLarge,
        }
    }
}

/// RGBA8 image, row by row, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Image {
    /// Transparent image of the given size; `None` if the size is zero or exceeds `max_bytes`.
    pub fn blank(width: u32, height: u32, max_bytes: usize) -> Option<Image> {
        let n = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if width == 0 || height == 0 || n > max_bytes {
            return None;
        }
        Some(Image { width, height, rgba: vec![0; n] })
    }

    /// Builds an image from raw RGB (3 bytes) or RGBA (4 bytes) pixels.
    pub fn from_raw(width: u32, height: u32, channels: usize, data: &[u8]) -> Result<Image, GfxError> {
        let px = (width as usize).checked_mul(height as usize).ok_or(GfxError::TooLarge)?;
        if width == 0 || height == 0 {
            return Err(GfxError::Invalid("zero dimensions"));
        }
        let need = px.checked_mul(channels).ok_or(GfxError::TooLarge)?;
        if data.len() < need {
            return Err(GfxError::Truncated);
        }
        if data.len() > need {
            return Err(GfxError::Invalid("too much data"));
        }
        let rgba = if channels == 4 {
            data.to_vec()
        } else {
            let mut v = Vec::with_capacity(px * 4);
            for p in data.chunks_exact(3) {
                v.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
            v
        };
        Ok(Image { width, height, rgba })
    }

    /// Memory size occupied by the pixels.
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }

    /// Pixel (x, y); transparent when outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

/// “Source over destination” compositing (non-premultiplied alpha).
pub fn blend_over(dst: [u8; 4], src: [u8; 4]) -> [u8; 4] {
    let sa = src[3] as u32;
    if sa == 255 {
        return src;
    }
    if sa == 0 {
        return dst;
    }
    let da = dst[3] as u32;
    // output alpha over 255*255 to limit rounding
    let oa = sa * 255 + da * (255 - sa);
    if oa == 0 {
        return [0; 4];
    }
    let mut out = [0u8; 4];
    for c in 0..3 {
        let num = src[c] as u32 * sa * 255 + dst[c] as u32 * da * (255 - sa);
        out[c] = ((num + oa / 2) / oa).min(255) as u8;
    }
    out[3] = ((oa + 127) / 255).min(255) as u8;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend() {
        assert_eq!(blend_over([1, 2, 3, 4], [9, 9, 9, 255]), [9, 9, 9, 255]);
        assert_eq!(blend_over([1, 2, 3, 4], [9, 9, 9, 0]), [1, 2, 3, 4]);
        let m = blend_over([0, 0, 0, 255], [255, 255, 255, 128]);
        assert!(m[0] > 120 && m[0] < 135 && m[3] == 255);
    }

    #[test]
    fn from_raw_verifie() {
        assert!(Image::from_raw(2, 1, 3, &[0; 6]).is_ok());
        assert_eq!(Image::from_raw(2, 1, 3, &[0; 5]), Err(GfxError::Truncated));
        assert!(Image::from_raw(2, 1, 4, &[0; 9]).is_err());
        assert!(Image::blank(0, 1, 100).is_none());
        assert!(Image::blank(100, 100, 100).is_none());
    }
}
