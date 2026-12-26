//! Kitty graphics protocol: from the payload (direct, file, temporary file, shared
//! memory; zlib; RGB/RGBA/PNG) to an RGBA [`Image`].
//!
//! Error codes and messages follow those of Ghostty (graphics_image.zig / graphics_exec.zig).

// [termira] File taken from the Ghostty project (https://github.com/ghostty-org/ghostty), rewritten in Rust
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// Original license: MIT (see third_party/ and VENDORED.md)
// Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors
// Modifications for termira: partial port (loading only), I/O via std, internal zlib and PNG.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::base64;
use crate::image::Image;
use crate::inflate::zlib_decompress;
use crate::kitty_cmd::Command;
use crate::png::{self, PngLimits};
use crate::store::Limits;

/// Load failure; [`LoadError::message`] gives the text returned to the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    InvalidData,
    InsufficientData,
    DecompressionFailed,
    UnsupportedFormat,
    UnsupportedMedium,
    DimensionsRequired,
    DimensionsTooLarge,
    FileNotFound,
    FileNotAllowed,
    TemporaryFileRejected,
    NoMemory,
}

impl LoadError {
    pub fn message(self) -> &'static str {
        match self {
            LoadError::InvalidData => "EINVAL: invalid data",
            LoadError::InsufficientData => "ENODATA: insufficient data",
            LoadError::DecompressionFailed => "EINVAL: decompression failed",
            LoadError::UnsupportedFormat => "EINVAL: unsupported format",
            LoadError::UnsupportedMedium => "EINVAL: unsupported medium",
            LoadError::DimensionsRequired => "EINVAL: dimensions required",
            LoadError::DimensionsTooLarge => "EINVAL: dimensions too large",
            // The documentation requires a single identical reply for every file-read
            // failure (no information leak about the file system).
            LoadError::FileNotFound | LoadError::FileNotAllowed | LoadError::TemporaryFileRejected => "EBADF:Failed to read image file",
            LoadError::NoMemory => "ENOMEM: out of memory",
        }
    }
}

fn read_limited(path: &Path, offset: u64, size: u64, max: usize) -> Result<Vec<u8>, LoadError> {
    let mut f = std::fs::File::open(path).map_err(|_| LoadError::FileNotFound)?;
    let md = f.metadata().map_err(|_| LoadError::FileNotFound)?;
    if !md.is_file() {
        return Err(LoadError::FileNotAllowed);
    }
    f.seek(SeekFrom::Start(offset)).map_err(|_| LoadError::InvalidData)?;
    let want = if size == 0 { max as u64 } else { size.min(max as u64) };
    let mut buf = Vec::new();
    f.take(want.saturating_add(1)).read_to_end(&mut buf).map_err(|_| LoadError::InvalidData)?;
    if buf.len() > max || (size != 0 && size > max as u64) {
        return Err(LoadError::DimensionsTooLarge);
    }
    if size != 0 && (buf.len() as u64) < size {
        return Err(LoadError::FileNotFound); // file shorter than announced
    }
    Ok(buf)
}

fn temp_dirs() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("/tmp"), PathBuf::from("/dev/shm"), std::env::temp_dir()];
    v.retain(|p| p.exists());
    v.iter_mut().for_each(|p| *p = p.canonicalize().unwrap_or_else(|_| p.clone()));
    v
}

/// Reads the image bytes according to the medium. Returns the bytes and a file to delete.
fn fetch(cmd: &Command, b64: &[u8], limits: &Limits) -> Result<(Vec<u8>, Option<PathBuf>), LoadError> {
    let medium = cmd.chr(b't', b'd');
    if medium == b'd' {
        return base64::decode(b64).map(|d| (d, None)).ok_or(LoadError::InvalidData);
    }
    if !limits.allow_files {
        return Err(LoadError::UnsupportedMedium);
    }
    let name = base64::decode(b64).ok_or(LoadError::InvalidData)?;
    let name = String::from_utf8(name).map_err(|_| LoadError::InvalidData)?;
    if name.is_empty() || name.len() > 4096 || name.contains('\0') {
        return Err(LoadError::InvalidData);
    }
    let (offset, size) = (cmd.u32(b'O') as u64, cmd.u32(b'S') as u64);
    let max = limits.max_image_bytes;
    match medium {
        b'f' | b't' => {
            let canon = Path::new(&name).canonicalize().map_err(|_| LoadError::FileNotFound)?;
            if ["/proc", "/sys", "/dev"].iter().any(|p| canon.starts_with(p)) && !canon.starts_with("/dev/shm") {
                return Err(LoadError::FileNotAllowed);
            }
            if medium == b't' {
                let ok_dir = temp_dirs().iter().any(|d| canon.starts_with(d));
                if !ok_dir || !canon.to_string_lossy().contains("tty-graphics-protocol") {
                    return Err(LoadError::TemporaryFileRejected);
                }
            }
            let data = read_limited(&canon, offset, size, max);
            let del = (medium == b't').then_some(canon);
            match data {
                Ok(d) => Ok((d, del)),
                Err(e) => {
                    if let Some(p) = del {
                        let _ = std::fs::remove_file(p);
                    }
                    Err(e)
                }
            }
        }
        b's' => {
            let n = name.trim_start_matches('/');
            if n.is_empty() || n.contains('/') || n.contains("..") {
                return Err(LoadError::FileNotAllowed);
            }
            let path = Path::new("/dev/shm").join(n);
            let d = read_limited(&path, offset, size, max)?;
            Ok((d, Some(path)))
        }
        _ => Err(LoadError::UnsupportedMedium),
    }
}

/// Loads a complete image from the initial command and the accumulated base64 payload.
pub fn load(cmd: &Command, b64: &[u8], limits: &Limits) -> Result<Image, LoadError> {
    let format = if cmd.has(b'f') { cmd.u32(b'f') } else { 32 };
    let (w, h) = (cmd.u32(b's'), cmd.u32(b'v'));
    let zlib = cmd.chr(b'o', 0) == b'z';
    if cmd.has(b'o') && !zlib {
        return Err(LoadError::UnsupportedFormat);
    }
    let channels = match format {
        24 => 3usize,
        32 => 4,
        100 => 0,
        _ => return Err(LoadError::UnsupportedFormat),
    };
    if channels != 0 {
        if w == 0 || h == 0 {
            return Err(LoadError::DimensionsRequired);
        }
        let n = (w as usize).checked_mul(h as usize).and_then(|p| p.checked_mul(4));
        if w > limits.max_side || h > limits.max_side || !matches!(n, Some(n) if n <= limits.max_image_bytes) {
            return Err(LoadError::DimensionsTooLarge);
        }
    }
    let (mut data, to_delete) = fetch(cmd, b64, limits)?;
    if let Some(p) = to_delete {
        let _ = std::fs::remove_file(p);
    }
    if zlib {
        let bound = if channels == 0 { limits.max_image_bytes } else { w as usize * h as usize * channels };
        data = zlib_decompress(&data, bound).map_err(|_| LoadError::DecompressionFailed)?;
    }
    if channels == 0 {
        let lim = PngLimits { max_pixels: (limits.max_image_bytes / 4) as u64, max_side: limits.max_side };
        return png::decode(&data, &lim).map_err(|e| match e {
            crate::image::GfxError::TooLarge => LoadError::DimensionsTooLarge,
            _ => LoadError::InvalidData,
        });
    }
    let need = w as usize * h as usize * channels;
    if data.len() < need {
        return Err(LoadError::InsufficientData);
    }
    if data.len() > need {
        return Err(LoadError::InvalidData);
    }
    Image::from_raw(w, h, channels, &data).map_err(|_| LoadError::InvalidData)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::{encode_rgba, zlib_stored};

    fn cmd(s: &str) -> Command {
        Command::parse(s.as_bytes()).unwrap()
    }

    #[test]
    fn direct_rgb_rgba_png_zlib() {
        let lim = Limits::default();
        let rgb = base64::encode(&[1, 2, 3, 4, 5, 6]);
        let img = load(&cmd("f=24,s=2,v=1"), rgb.as_bytes(), &lim).unwrap();
        assert_eq!(img.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
        let rgba = base64::encode(&[1, 2, 3, 4]);
        assert_eq!(load(&cmd("s=1,v=1"), rgba.as_bytes(), &lim).unwrap().rgba, [1, 2, 3, 4]);
        let png = encode_rgba(1, 1, &[9, 8, 7, 6]);
        assert_eq!(load(&cmd("f=100"), base64::encode(&png).as_bytes(), &lim).unwrap().rgba, [9, 8, 7, 6]);
        let z = zlib_stored(&[1, 2, 3, 4]);
        assert_eq!(load(&cmd("s=1,v=1,o=z"), base64::encode(&z).as_bytes(), &lim).unwrap().rgba, [1, 2, 3, 4]);
    }

    #[test]
    fn erreurs() {
        let lim = Limits::default();
        let b = base64::encode(&[1, 2, 3]);
        assert_eq!(load(&cmd("s=1,v=1"), b.as_bytes(), &lim), Err(LoadError::InsufficientData));
        assert_eq!(load(&cmd("f=24,s=1,v=1,o=z"), b.as_bytes(), &lim), Err(LoadError::DecompressionFailed));
        assert_eq!(load(&cmd("f=7,s=1,v=1"), b.as_bytes(), &lim), Err(LoadError::UnsupportedFormat));
        assert_eq!(load(&cmd("f=24"), b.as_bytes(), &lim), Err(LoadError::DimensionsRequired));
        assert_eq!(load(&cmd("f=24,s=99999,v=99999"), b.as_bytes(), &lim), Err(LoadError::DimensionsTooLarge));
        assert_eq!(load(&cmd("f=100"), b.as_bytes(), &lim), Err(LoadError::InvalidData));
        assert_eq!(load(&cmd("f=24,s=1,v=1"), b"!!!!", &lim), Err(LoadError::InvalidData));
        let no_files = Limits { allow_files: false, ..Limits::default() };
        assert_eq!(load(&cmd("t=f,f=100"), b"L3RtcC94", &no_files), Err(LoadError::UnsupportedMedium));
    }

    #[test]
    fn fichier_et_temporaire() {
        let dir = std::env::temp_dir();
        let png = encode_rgba(1, 1, &[1, 1, 1, 255]);
        let p = dir.join(format!("trgfx-{}.png", std::process::id()));
        std::fs::write(&p, &png).unwrap();
        let b64 = base64::encode(p.to_string_lossy().as_bytes());
        let lim = Limits::default();
        assert!(load(&cmd("t=f,f=100"), b64.as_bytes(), &lim).is_ok());
        assert!(p.exists());
        // t=t requires “tty-graphics-protocol” in the name
        assert_eq!(load(&cmd("t=t,f=100"), b64.as_bytes(), &lim), Err(LoadError::TemporaryFileRejected));
        let t = dir.join(format!("tty-graphics-protocol-{}.png", std::process::id()));
        std::fs::write(&t, &png).unwrap();
        let tb = base64::encode(t.to_string_lossy().as_bytes());
        assert!(load(&cmd("t=t,f=100"), tb.as_bytes(), &lim).is_ok());
        assert!(!t.exists(), "the temporary file must be deleted");
        assert_eq!(load(&cmd("t=f,f=100"), b"L25vbi9leGlzdGU=", &lim), Err(LoadError::FileNotFound));
        // No /proc on macOS nor (by default) on FreeBSD: a /dev node is refused by the same rule.
        #[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
        let proc = base64::encode(b"/proc/self/status");
        #[cfg(any(target_os = "macos", target_os = "freebsd"))]
        let proc = base64::encode(b"/dev/null");
        assert_eq!(load(&cmd("t=f,f=100"), proc.as_bytes(), &lim), Err(LoadError::FileNotAllowed));
        let _ = std::fs::remove_file(p);
    }
}
