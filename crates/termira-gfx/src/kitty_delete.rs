//! Kitty graphics protocol: deletion (`a=d`, key `d=`).
//!
//! Lowercase: removes placements; uppercase: also frees the data of images that have
//! no placement left.

// [termira] File taken from the Ghostty project (https://github.com/ghostty-org/ghostty), rewritten in Rust
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// Original license: MIT (see third_party/ and VENDORED.md)
// Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors
// Modifications for termira: partial port (semantics of deletion actions), absolute rows.

use std::collections::BTreeSet;

use crate::kitty_cmd::Command;
use crate::placement::{Placement, PlacementKey, PlacementTable};
use crate::sink::Geometry;
use crate::store::ImageStore;

fn cell_hit(table: &PlacementTable, p: &Placement, row: i64, col: i64) -> bool {
    match table.position(&p.key) {
        Some((r, c)) => r <= row && row < r + p.rows as i64 && c <= col && col < c + p.cols as i64,
        None => false,
    }
}

/// Runs the deletion described by `cmd`. Returns the number of placements removed.
pub fn delete(cmd: &Command, store: &mut ImageStore, table: &mut PlacementTable, geom: &Geometry) -> usize {
    let d = cmd.chr(b'd', b'a');
    let free = d.is_ascii_uppercase();
    let top = geom.top_row;
    let bottom = top + geom.rows as i64 - 1;
    // 1-based screen coordinates -> absolute.
    let (sx, sy) = (cmd.i32(b'x') as i64 - 1, cmd.i32(b'y') as i64 - 1 + top);
    let mut images: BTreeSet<u32> = BTreeSet::new();
    let mut remove_images: Vec<u32> = Vec::new();

    let doomed: Vec<PlacementKey> = match d.to_ascii_lowercase() {
        b'a' => table.in_rows(top, bottom).iter().map(|p| p.key).collect(),
        b'i' | b'n' => {
            let id = if d.eq_ignore_ascii_case(&b'i') { cmd.image_id() } else { store.by_number(cmd.image_number()).map_or(0, |i| i.id) };
            let pid = cmd.placement_id();
            if id != 0 && free && pid == 0 {
                remove_images.push(id);
            }
            table.iter().filter(|p| p.key.image == id && (pid == 0 || (!p.key.auto && p.key.id == pid))).map(|p| p.key).collect()
        }
        b'c' => {
            let (r, c) = (geom.cursor_row, geom.cursor_col as i64);
            table.iter().filter(|p| !p.virtual_ && cell_hit(table, p, r, c)).map(|p| p.key).collect()
        }
        b'p' => table.iter().filter(|p| !p.virtual_ && cell_hit(table, p, sy, sx)).map(|p| p.key).collect(),
        b'q' => {
            let z = cmd.i32(b'z');
            table.iter().filter(|p| !p.virtual_ && p.z == z && cell_hit(table, p, sy, sx)).map(|p| p.key).collect()
        }
        b'r' => {
            let (lo, hi) = (cmd.u32(b'x'), cmd.u32(b'y'));
            if lo == 0 || hi < lo {
                return 0;
            }
            if free {
                remove_images.extend(store.ids().into_iter().filter(|&i| (lo..=hi).contains(&i)));
            }
            table.iter().filter(|p| (lo..=hi).contains(&p.key.image)).map(|p| p.key).collect()
        }
        b'x' => table
            .iter()
            .filter(|p| !p.virtual_ && table.position(&p.key).is_some_and(|(_, c)| c <= sx && sx < c + p.cols as i64))
            .map(|p| p.key)
            .collect(),
        b'y' => table
            .iter()
            .filter(|p| !p.virtual_ && table.position(&p.key).is_some_and(|(r, _)| r <= sy && sy < r + p.rows as i64))
            .map(|p| p.key)
            .collect(),
        b'z' => {
            let z = cmd.i32(b'z');
            table.iter().filter(|p| p.z == z).map(|p| p.key).collect()
        }
        b'f' => {
            // Deletes the animation frames, keeps the root image.
            for id in store.ids() {
                if let Some(i) = store.get_mut(id) {
                    i.frames.truncate(1);
                    i.anim = Default::default();
                }
            }
            store.recount();
            return 0;
        }
        _ => return 0,
    };

    let mut removed = 0;
    for k in &doomed {
        images.insert(k.image);
        removed += table.remove(k);
    }
    if free {
        for id in images {
            if !table.image_in_use(id) {
                remove_images.push(id);
            }
        }
    }
    for id in remove_images {
        table.remove_image(id);
        store.remove(id);
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Image;
    use crate::store::{Limits, StoredImage};

    fn setup() -> (ImageStore, PlacementTable, Geometry) {
        let mut s = ImageStore::new(Limits::default());
        for id in 1..=3 {
            let mut i = StoredImage::new(id, id + 10, Image { width: 1, height: 1, rgba: vec![0; 4] });
            i.number = id + 10;
            s.insert(i, &|_| false).unwrap();
        }
        let mut t = PlacementTable::new();
        for (id, row, col, z) in [(1u32, 0i64, 0u32, 0i32), (2, 5, 10, 3), (3, 5, 20, 3)] {
            let mut p = Placement::new(PlacementKey { image: id, auto: false, id: 1 }, row, col);
            p.cols = 4;
            p.rows = 2;
            p.z = z;
            t.add(p);
        }
        (s, t, Geometry { cursor_row: 5, cursor_col: 11, ..Geometry::default() })
    }

    fn run(d: &str) -> (usize, usize, usize) {
        let (mut s, mut t, g) = setup();
        let n = delete(&Command::parse(d.as_bytes()).unwrap(), &mut s, &mut t, &g);
        (n, t.len(), s.len())
    }

    #[test]
    fn actions() {
        assert_eq!(run("d=a"), (3, 0, 3));
        assert_eq!(run("d=A"), (3, 0, 0));
        assert_eq!(run("d=i,i=2"), (1, 2, 3));
        assert_eq!(run("d=I,i=2"), (1, 2, 2));
        assert_eq!(run("d=n,I=13"), (1, 2, 3));
        assert_eq!(run("d=N,I=13"), (1, 2, 2));
        assert_eq!(run("d=c"), (1, 2, 3));
        assert_eq!(run("d=p,x=12,y=7"), (1, 2, 3));
        assert_eq!(run("d=q,x=12,y=7,z=0"), (0, 3, 3));
        assert_eq!(run("d=q,x=12,y=7,z=3"), (1, 2, 3));
        assert_eq!(run("d=r,x=2,y=3"), (2, 1, 3));
        assert_eq!(run("d=R,x=2,y=3"), (2, 1, 1));
        assert_eq!(run("d=x,x=22"), (1, 2, 3));
        assert_eq!(run("d=y,y=1"), (1, 2, 3));
        assert_eq!(run("d=Z,z=3"), (2, 1, 1));
        assert_eq!(run("d=i,i=2,p=9"), (0, 3, 3));
        assert_eq!(run("d=k"), (0, 3, 3));
    }
}
