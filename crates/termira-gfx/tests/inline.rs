//! Sixel (DCS) and iTerm2 (OSC 1337) through the `Graphics` facade, plus Kitty shared memory.

use termira_gfx::encode::encode_rgba;
use termira_gfx::sink::RecordingSink;
use termira_gfx::{base64, Geometry, Graphics};

fn setup() -> (Graphics, RecordingSink) {
    (Graphics::default(), RecordingSink::new(Geometry { cursor_row: 3, cursor_col: 2, ..Geometry::default() }))
}

fn sixel(g: &mut Graphics, s: &mut RecordingSink, params: &[u16], body: &str) {
    g.dcs_hook(params, &[], 'q');
    body.bytes().for_each(|b| g.dcs_put(b));
    g.dcs_unhook(s);
}

#[test]
fn sixel_place_l_image_et_descend_le_curseur() {
    let (mut g, mut s) = setup();
    // 10 columns, 12 pixels tall = 2 bands; 10x20 cells -> 1 column, 1 row
    sixel(&mut g, &mut s, &[0, 1], "#1;2;0;0;100#1!10~-!10~");
    let v = g.visible(&s.geom);
    assert_eq!(v.len(), 1);
    assert_eq!((v[0].img_w, v[0].img_h), (10, 12));
    assert_eq!((v[0].row, v[0].col, v[0].cols, v[0].rows), (3, 2, 1, 1));
    assert_eq!(s.advances, vec![(1, 1, true)]);
    assert_eq!(g.core.store.len(), 1);
    // empty data: nothing
    sixel(&mut g, &mut s, &[], "");
    assert_eq!(g.core.table.len(), 1);
    // non-Sixel DCS ignored
    g.dcs_hook(&[], b"$", 'q');
    g.dcs_put(b'~');
    g.dcs_unhook(&mut s);
    assert_eq!(g.core.table.len(), 1);
}

#[test]
fn sixel_trop_grand_est_borne() {
    let mut g = Graphics::new(termira_gfx::Limits { max_side: 50, ..Default::default() });
    let mut s = RecordingSink::new(Geometry::default());
    sixel(&mut g, &mut s, &[], "!100~");
    let v = g.visible(&s.geom);
    assert!(v.is_empty() || v[0].img_w <= 50);
}

#[test]
fn iterm_file_inline() {
    let (mut g, mut s) = setup();
    let png = base64::encode(&encode_rgba(20, 40, &[128; 20 * 40 * 4]));
    g.osc_1337(format!("File=name=YS5wbmc=;size=1;inline=1:{png}").as_bytes(), &mut s);
    let v = g.visible(&s.geom);
    assert_eq!(v.len(), 1);
    assert_eq!((v[0].cols, v[0].rows), (2, 2)); // 20x40 px in 10x20 cells
    assert_eq!(s.advances.last(), Some(&(2, 2, true)));
    // forced width: the height follows the aspect ratio
    g.osc_1337(format!("File=inline=1;width=4:{png}").as_bytes(), &mut s);
    let v = g.visible(&s.geom);
    assert_eq!(v.len(), 2);
    assert_eq!((v[1].cols, v[1].rows), (4, 4));
    // inline absent or 0, invalid base64, not a PNG: nothing more
    g.osc_1337(format!("File=inline=0:{png}").as_bytes(), &mut s);
    g.osc_1337(b"File=inline=1:@@@@", &mut s);
    g.osc_1337(format!("File=inline=1:{}", base64::encode(b"GIF89a....")).as_bytes(), &mut s);
    g.osc_1337(b"File=inline=1", &mut s);
    g.osc_1337(b"Autre=1", &mut s);
    assert_eq!(g.visible(&s.geom).len(), 2);
}

#[test]
fn orphelines_nettoyees_apres_effacement() {
    let (mut g, mut s) = setup();
    sixel(&mut g, &mut s, &[], "~");
    assert_eq!(g.core.store.len(), 1);
    g.clear_screen(&Geometry { top_row: 0, rows: 24, ..Geometry::default() });
    assert!(g.core.store.is_empty() && g.core.table.is_empty());
}

#[test]
fn memoire_partagee_kitty_lit_puis_supprime() {
    if !std::path::Path::new("/dev/shm").is_dir() {
        return;
    }
    let (mut g, mut s) = setup();
    let name = format!("trgfx-shm-{}", std::process::id());
    std::fs::write(std::path::Path::new("/dev/shm").join(&name), [10u8, 20, 30, 40]).unwrap();
    let b64 = base64::encode(format!("/{name}").as_bytes());
    g.apc_start();
    g.apc_put(format!("Gi=1,t=s,s=1,v=1;{b64}").as_bytes());
    g.apc_end(&mut s);
    assert_eq!(s.last_reply(), "\x1b_Gi=1;OK\x1b\\");
    assert_eq!(&g.core.store.get(1).unwrap().frames[0].rgba[..], &[10, 20, 30, 40]);
    assert!(!std::path::Path::new("/dev/shm").join(&name).exists(), "the object must be deleted");
}
