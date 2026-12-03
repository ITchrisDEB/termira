//! Font discovery without fontconfig: walks font directories and reads the
//! `name` table (without loading entire files), with a fallback to `fc-match` if it exists.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{FontError, Result};
use crate::name::Names;
use crate::sfnt::{parse_directory, TableRecord};
use crate::tables::{Head, Os2, Post};

/// Maximum directory walk depth.
const MAX_DEPTH: usize = 10;
/// Maximum size read for a `name` table.
const MAX_NAME_BYTES: u32 = 1 << 20;

/// Description of an installed font.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontInfo {
    pub path: PathBuf,
    /// Index in the collection (0 for a single file).
    pub index: u32,
    pub names: Names,
    pub weight: u16,
    pub italic: bool,
    pub monospaced: bool,
}

/// Search criteria.
#[derive(Debug, Clone)]
pub struct Query<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub italic: bool,
}

/// Usual font directories (system and user).
pub fn font_dirs() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("/usr/share/fonts"), PathBuf::from("/usr/local/share/fonts")];
    if let Some(dirs) = std::env::var_os("XDG_DATA_DIRS") {
        v.extend(std::env::split_paths(&dirs).map(|p| p.join("fonts")));
    }
    if let Some(d) = std::env::var_os("XDG_DATA_HOME") {
        v.push(PathBuf::from(d).join("fonts"));
    }
    if let Some(h) = std::env::var_os("HOME") {
        let h = PathBuf::from(h);
        v.push(h.join(".local/share/fonts"));
        v.push(h.join(".fonts"));
        if cfg!(target_os = "macos") {
            v.push(h.join("Library/Fonts"));
        }
    }
    if cfg!(target_os = "macos") {
        // Menlo, Monaco, SF Mono (copied from /Applications/Utilities/Terminal.app/Contents/Resources/Fonts), Courier...
        v.extend(["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"].map(PathBuf::from));
    }
    let mut seen = Vec::new();
    v.retain(|p| p.is_dir() && !seen.contains(p) && {
        seen.push(p.clone());
        true
    });
    v
}

/// Walks `dirs` recursively and describes every readable font (errors ignored).
pub fn scan_dirs(dirs: &[PathBuf]) -> Vec<FontInfo> {
    let mut files = Vec::new();
    for d in dirs {
        collect(d, 0, &mut files);
    }
    files.sort();
    files.dedup();
    files.iter().flat_map(|f| read_infos(f).unwrap_or_default()).collect()
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, depth + 1, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| matches!(x.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc"))
        {
            out.push(p);
        }
    }
}

fn read_at(f: &mut File, off: u64, len: usize) -> Result<Vec<u8>> {
    f.seek(SeekFrom::Start(off))?;
    let mut buf = vec![0u8; len];
    let mut got = 0;
    while got < len {
        let n = f.read(&mut buf[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    buf.truncate(got);
    Ok(buf)
}

/// Reads the descriptions of every font in a file (partial read).
pub fn read_infos(path: &Path) -> Result<Vec<FontInfo>> {
    let mut f = File::open(path)?;
    let head = read_at(&mut f, 0, 12)?;
    let count = crate::sfnt::font_count(&head)?;
    let mut out = Vec::new();
    for index in 0..count.min(256) {
        let off = if count == 1 && head.get(..4) != Some(b"ttcf") {
            0
        } else {
            let o = read_at(&mut f, 12 + 4 * index as u64, 4)?;
            crate::reader::u32_at(&o, 0)? as u64
        };
        let hdr = read_at(&mut f, off, 12)?;
        let n = crate::reader::u16_at(&hdr, 4)? as usize;
        let dir = read_at(&mut f, off, 12 + 16 * n.min(512))?;
        let (_, recs) = parse_directory(&dir, 0)?;
        if let Ok(info) = info_from_file(&mut f, &recs, path, index) {
            out.push(info);
        }
    }
    Ok(out)
}

fn info_from_file(f: &mut File, recs: &[TableRecord], path: &Path, index: u32) -> Result<FontInfo> {
    let mut load = |tag: &[u8; 4], max: u32| -> Result<Option<Vec<u8>>> {
        let Some(r) = recs.iter().find(|r| &r.tag == tag) else { return Ok(None) };
        read_at(f, r.offset as u64, r.length.min(max) as usize).map(Some)
    };
    let head = load(b"head", 64)?.ok_or(FontError::MissingTable("head"))?;
    let head = Head::parse(&head)?;
    let names = match load(b"name", MAX_NAME_BYTES)? {
        Some(t) => Names::parse(&t)?,
        None => Names::default(),
    };
    let os2 = load(b"OS/2", 96)?.and_then(|t| Os2::parse(&t).ok());
    let post = load(b"post", 16)?.and_then(|t| Post::parse(&t).ok()).unwrap_or_default();
    Ok(FontInfo {
        path: path.to_path_buf(),
        index,
        names,
        weight: os2.map_or(400, |o| o.weight),
        italic: head.mac_style & 2 != 0 || os2.is_some_and(|o| o.italic),
        monospaced: post.is_fixed_pitch,
    })
}

/// Best font among `infos` for `q` (exact family, case-insensitive, then weight/italic).
pub fn best_match<'i>(infos: &'i [FontInfo], q: &Query) -> Option<&'i FontInfo> {
    let fam = q.family.to_lowercase();
    infos
        .iter()
        .filter(|i| i.names.family.to_lowercase() == fam)
        .min_by_key(|i| {
            let dw = (i.weight as i32 - q.weight as i32).unsigned_abs();
            (u32::from(i.italic != q.italic) * 10_000 + dw, i.index)
        })
}

/// Looks up a font: first by walking directories, then via `fc-match` if it exists.
pub fn locate(q: &Query) -> Option<FontInfo> {
    let infos = scan_dirs(&font_dirs());
    if let Some(i) = best_match(&infos, q) {
        return Some(i.clone());
    }
    fc_match(q)
}

/// Queries `fc-match` (optional); `None` if it is missing or fails.
pub fn fc_match(q: &Query) -> Option<FontInfo> {
    let mut pat = q.family.to_string();
    pat.push_str(&format!(":weight={}", fc_weight(q.weight)));
    if q.italic {
        pat.push_str(":slant=italic");
    }
    let out = Command::new("fc-match").args(["-f", "%{file}\n%{index}\n", &pat]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?;
    let mut l = s.lines();
    let path = PathBuf::from(l.next()?);
    let index: u32 = l.next()?.trim().parse().unwrap_or(0);
    // fc-match may return an index with variation bits: keep the low 16 bits.
    let index = index & 0xFFFF;
    read_infos(&path).ok()?.into_iter().find(|i| i.index == index)
}

/// OpenType weight (100-900) -> fontconfig value.
fn fc_weight(w: u16) -> u32 {
    match w {
        0..=149 => 0,
        150..=249 => 40,
        250..=349 => 50,
        350..=449 => 80,
        450..=549 => 100,
        550..=649 => 180,
        650..=749 => 200,
        750..=849 => 205,
        _ => 210,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(family: &str, weight: u16, italic: bool) -> FontInfo {
        FontInfo {
            path: PathBuf::from("x.ttf"),
            index: 0,
            names: Names { family: family.into(), ..Names::default() },
            weight,
            italic,
            monospaced: true,
        }
    }

    #[test]
    fn choix_graisse_et_italique() {
        let v = [info("Foo", 400, false), info("Foo", 700, false), info("Foo", 400, true), info("Bar", 400, false)];
        let q = |w, i| Query { family: "foo", weight: w, italic: i };
        assert_eq!(best_match(&v, &q(700, false)).unwrap().weight, 700);
        assert!(best_match(&v, &q(400, true)).unwrap().italic);
        assert!(best_match(&v, &Query { family: "baz", weight: 400, italic: false }).is_none());
    }

    #[test]
    fn fichiers_invalides() {
        assert!(read_infos(Path::new("/nonexistent/x.ttf")).is_err());
        assert!(scan_dirs(&[PathBuf::from("/nonexistent")]).is_empty());
    }
}
