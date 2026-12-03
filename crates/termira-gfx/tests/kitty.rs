//! Kitty protocol end to end: APC sequences -> replies, storage, placements.

use termira_gfx::base64;
use termira_gfx::encode::{encode_rgba, zlib_stored};
use termira_gfx::sink::RecordingSink;
use termira_gfx::{Geometry, Graphics, Limits};

fn setup() -> (Graphics, RecordingSink) {
    (Graphics::default(), RecordingSink::new(Geometry { cursor_row: 10, cursor_col: 3, ..Geometry::default() }))
}

fn apc(g: &mut Graphics, s: &mut RecordingSink, body: &str) {
    g.apc_start();
    g.apc_put(format!("G{body}").as_bytes());
    g.apc_end(s);
}

fn px(n: u32) -> String {
    // n RGBA pixels, base64-encoded
    base64::encode(&(0..n * 4).map(|i| i as u8).collect::<Vec<u8>>())
}

fn png_b64(w: u32, h: u32) -> String {
    base64::encode(&encode_rgba(w, h, &vec![200; (w * h * 4) as usize]))
}

#[test]
fn requete_de_support() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("i=31,s=1,v=1,a=q,t=d,f=24;{}", base64::encode(&[1, 2, 3])));
    assert_eq!(s.last_reply(), "\x1b_Gi=31;OK\x1b\\");
    assert!(g.core.store.is_empty(), "a query stores nothing");
    apc(&mut g, &mut s, "i=32,s=1,v=1,a=q,f=24;AA");
    assert!(s.last_reply().contains("ENODATA") || s.last_reply().contains("EINVAL"), "{}", s.last_reply());
    apc(&mut g, &mut s, "i=33,a=q,f=99;AAAA");
    assert!(s.last_reply().contains("EINVAL: unsupported format"));
    let n = s.replies.len();
    apc(&mut g, &mut s, "a=q,f=24,s=1,v=1;AAAA"); // no id: no reply
    assert_eq!(s.replies.len(), n);
}

#[test]
fn transmission_png_et_affichage_immediat() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("a=T,f=100,i=7,c=4,r=2,z=-3;{}", png_b64(20, 20)));
    assert_eq!(s.last_reply(), "\x1b_Gi=7;OK\x1b\\");
    let items = g.visible(&s.geom);
    assert_eq!(items.len(), 1);
    let it = &items[0];
    assert_eq!((it.row, it.col, it.cols, it.rows, it.z), (10, 3, 4, 2, -3));
    assert_eq!((it.img_w, it.img_h), (20, 20));
    // the cursor moved down by rows-1 then advanced by cols columns
    assert_eq!(s.advances, vec![(4, 2, false)]);
    assert_eq!(s.geom.cursor_row, 11);
    // C=1: the cursor does not move
    apc(&mut g, &mut s, &format!("a=T,f=100,i=8,C=1;{}", png_b64(10, 10)));
    assert_eq!(s.advances.len(), 1);
}

#[test]
fn morceaux_et_q_heritee() {
    let (mut g, mut s) = setup();
    let data = px(4);
    let (a, rest) = data.split_at(8);
    let (b, c) = rest.split_at(4);
    apc(&mut g, &mut s, &format!("i=5,s=2,v=2,f=32,m=1,q=1;{a}"));
    apc(&mut g, &mut s, &format!("m=1;{b}"));
    assert!(s.replies.is_empty());
    assert!(g.core.kitty.is_loading());
    apc(&mut g, &mut s, &format!("m=0;{c}"));
    assert!(s.replies.is_empty(), "inherited q=1: no OK");
    let img = g.core.store.get(5).expect("stored image");
    assert_eq!((img.width, img.height), (2, 2));
    assert_eq!(&img.frames[0].rgba[..4], &[0, 1, 2, 3]);
    assert!(!g.core.kitty.is_loading());
}

#[test]
fn transmission_non_directe_abandonne_le_chargement() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, "i=1,s=1,v=1,m=1;AAAA");
    assert!(g.core.kitty.is_loading());
    apc(&mut g, &mut s, "i=2,t=f,f=100;L25vbi9leGlzdGU="); // nonexistent file
    assert!(!g.core.kitty.is_loading());
    assert!(s.last_reply().contains("i=2") && s.last_reply().contains("EBADF:Failed to read image file"));
}

#[test]
fn placements_ids_z_et_remplacement() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("i=1,f=100;{}", png_b64(10, 20)));
    apc(&mut g, &mut s, "a=p,i=1,p=1,z=5,C=1");
    assert_eq!(s.last_reply(), "\x1b_Gi=1,p=1;OK\x1b\\");
    apc(&mut g, &mut s, "a=p,i=1,p=2,z=1,C=1");
    apc(&mut g, &mut s, "a=p,i=1,z=3,C=1"); // placement anonyme
    assert_eq!(g.visible(&s.geom).iter().map(|p| p.z).collect::<Vec<_>>(), vec![1, 3, 5]);
    // same id: replaces
    apc(&mut g, &mut s, "a=p,i=1,p=1,z=0,C=1");
    assert_eq!(g.core.table.len(), 3);
    assert_eq!(g.visible(&s.geom)[0].z, 0);
    // image inconnue
    apc(&mut g, &mut s, "a=p,i=99");
    assert!(s.last_reply().contains("ENOENT: image not found"));
    let n = s.replies.len();
    apc(&mut g, &mut s, "a=p"); // no id: no reply possible
    assert_eq!(s.replies.len(), n);
}

#[test]
fn quiet_et_exclusion_mutuelle() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("i=1,f=100,q=1;{}", png_b64(2, 2)));
    assert!(s.replies.is_empty());
    apc(&mut g, &mut s, "a=p,i=77,q=1");
    assert!(!s.replies.is_empty(), "q=1 still lets errors through");
    let n = s.replies.len();
    apc(&mut g, &mut s, "a=p,i=77,q=2");
    assert_eq!(s.replies.len(), n);
    apc(&mut g, &mut s, "a=p,i=1,I=2");
    assert!(s.last_reply().contains("mutually exclusive"));
}

#[test]
fn numero_d_image_et_identifiant_implicite() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("I=13,f=100;{}", png_b64(2, 2)));
    let r = s.last_reply();
    assert!(r.starts_with("\x1b_Gi=") && r.contains(",I=13;OK"), "{r}");
    let id = g.core.store.by_number(13).unwrap().id;
    apc(&mut g, &mut s, "a=p,I=13,C=1");
    assert!(s.last_reply().contains(&format!("i={id}")));
    let n = s.replies.len();
    apc(&mut g, &mut s, &format!("f=100;{}", png_b64(2, 2))); // ni i ni I
    assert_eq!(s.replies.len(), n);
    assert_eq!(g.core.store.len(), 2);
}

#[test]
fn suppression() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("a=T,i=1,f=100,C=1;{}", png_b64(10, 20)));
    apc(&mut g, &mut s, &format!("a=T,i=2,f=100,C=1,p=4;{}", png_b64(10, 20)));
    assert_eq!(g.core.table.len(), 2);
    apc(&mut g, &mut s, "a=d,d=i,i=1");
    assert_eq!(g.core.table.len(), 1);
    assert!(g.core.store.get(1).is_some());
    apc(&mut g, &mut s, "a=d,d=I,i=1");
    assert!(g.core.store.get(1).is_none());
    apc(&mut g, &mut s, "a=d,d=A");
    assert!(g.core.table.is_empty() && g.core.store.is_empty());
}

#[test]
fn placement_relatif_suit_le_parent() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("a=T,i=1,p=1,f=100,C=1;{}", png_b64(10, 20)));
    apc(&mut g, &mut s, &format!("i=2,f=100;{}", png_b64(10, 20)));
    apc(&mut g, &mut s, "a=p,i=2,p=1,P=1,Q=1,H=5,V=2");
    assert_eq!(s.last_reply(), "\x1b_Gi=2,p=1;OK\x1b\\");
    let v = g.visible(&s.geom);
    let child = v.iter().find(|p| p.image_id == 2).unwrap();
    assert_eq!((child.row, child.col), (12, 8));
    assert_eq!(s.advances.len(), 0, "relative placements do not move the cursor");
    apc(&mut g, &mut s, "a=p,i=1,p=1,P=2,Q=1");
    assert!(s.last_reply().contains("ECYCLE") || s.last_reply().contains("EINVAL"), "{}", s.last_reply());
    apc(&mut g, &mut s, "a=p,i=2,p=9,P=44,Q=1");
    assert!(s.last_reply().contains("ENOPARENT"));
    apc(&mut g, &mut s, "a=d,d=i,i=1,p=1");
    assert!(g.core.table.is_empty(), "the child disappears with its parent");
}

#[test]
fn fichier_et_zlib() {
    let (mut g, mut s) = setup();
    let path = std::env::temp_dir().join(format!("trgfx-kitty-{}.png", std::process::id()));
    std::fs::write(&path, encode_rgba(3, 3, &[9; 36])).unwrap();
    let p = base64::encode(path.to_string_lossy().as_bytes());
    apc(&mut g, &mut s, &format!("i=1,t=f,f=100;{p}"));
    assert_eq!(s.last_reply(), "\x1b_Gi=1;OK\x1b\\");
    assert_eq!(g.core.store.get(1).unwrap().width, 3);
    let _ = std::fs::remove_file(path);
    let z = base64::encode(&zlib_stored(&[1, 2, 3, 4, 5, 6, 7, 8]));
    apc(&mut g, &mut s, &format!("i=2,s=2,v=1,o=z;{z}"));
    assert_eq!(s.last_reply(), "\x1b_Gi=2;OK\x1b\\");
    apc(&mut g, &mut s, "i=3,s=2,v=1,o=z;AAAA");
    assert!(s.last_reply().contains("decompression failed"));
    let limits = Limits { allow_files: false, ..Limits::default() };
    let mut g2 = Graphics::new(limits);
    apc(&mut g2, &mut s, &format!("i=1,t=f,f=100;{p}"));
    assert!(s.last_reply().contains("unsupported medium"));
    // f=8 / f=16 (indexed colors) are not supported
    apc(&mut g, &mut s, "i=4,f=8,s=1,v=1;AA");
    assert!(s.last_reply().contains("unsupported format"));
}

#[test]
fn quota_et_eviction() {
    let limits = Limits { max_total_bytes: 3 * 400, ..Limits::default() }; // 3 images of 10x10
    let mut g = Graphics::new(limits);
    let mut s = RecordingSink::new(Geometry::default());
    for i in 1..=3 {
        apc(&mut g, &mut s, &format!("i={i},s=10,v=10,q=2;{}", px(100)));
    }
    apc(&mut g, &mut s, "a=p,i=1,C=1,q=2"); // 1 is in use
    apc(&mut g, &mut s, &format!("i=4,s=10,v=10;{}", px(100)));
    assert_eq!(s.last_reply(), "\x1b_Gi=4;OK\x1b\\");
    assert!(g.core.store.get(1).is_some(), "image with a placement kept");
    assert!(g.core.store.get(2).is_none(), "older one without a placement evicted");
    assert!(g.core.store.total_bytes() <= 1200);
    apc(&mut g, &mut s, &format!("i=5,s=100,v=100;{}", px(10_000)));
    assert!(s.last_reply().contains("ENOSPC"), "{}", s.last_reply());
}

#[test]
fn ancrage_a_des_lignes_stables() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("a=T,i=1,f=100,r=3,C=1;{}", png_b64(10, 10)));
    // the screen scrolls by 5 rows: the image is still at absolute row 10
    s.geom.top_row = 5;
    let v = g.visible(&s.geom);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].row, 10);
    // off the visible screen: no longer rendered, but still there
    s.geom.top_row = 100;
    assert!(g.visible(&s.geom).is_empty());
    assert_eq!(g.core.table.len(), 1);
    // left the history: removed
    g.drop_history_before(14);
    assert!(g.core.table.is_empty());
    // screen erase
    apc(&mut g, &mut s, &format!("a=T,i=2,f=100,C=1;{}", png_b64(10, 10)));
    s.geom.top_row = 0;
    g.clear_screen(&s.geom);
    assert!(g.core.table.is_empty());
}

#[test]
fn animation_par_le_protocole() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("i=1,s=2,v=2;{}", px(4)));
    apc(&mut g, &mut s, &format!("a=f,i=1,s=1,v=1,x=1,y=1,c=1,z=50;{}", px(1)));
    assert_eq!(s.last_reply(), "\x1b_Gi=1;OK\x1b\\");
    assert_eq!(g.core.store.get(1).unwrap().frames.len(), 2);
    apc(&mut g, &mut s, "a=a,i=1,s=3,v=1,r=1,z=50");
    assert_eq!(s.last_reply(), "\x1b_Gi=1;OK\x1b\\");
    g.tick(0);
    assert_eq!(g.next_deadline(), Some(50));
    assert!(g.tick(50));
    assert_eq!(g.core.store.get(1).unwrap().anim.current, 1);
    apc(&mut g, &mut s, "a=c,i=1,r=1,c=2,w=1,h=1");
    assert!(s.last_reply().contains("OK"));
    apc(&mut g, &mut s, "a=a,i=9,s=3");
    assert!(s.last_reply().contains("ENOENT: image not found"));
    apc(&mut g, &mut s, &format!("a=f,i=1,s=5,v=5;{}", px(25)));
    assert!(s.last_reply().contains("frame dimensions exceed image"));
}

#[test]
fn charge_trop_grosse_et_actions_inconnues() {
    let limits = Limits { max_payload_bytes: 100, ..Limits::default() };
    let mut g = Graphics::new(limits);
    let mut s = RecordingSink::new(Geometry::default());
    apc(&mut g, &mut s, &format!("i=1,s=10,v=10;{}", px(100)));
    assert!(s.last_reply().contains("ENOMEM"));
    assert!(g.core.store.is_empty());
    apc(&mut g, &mut s, "a=z,i=1");
    assert!(s.last_reply().contains("unknown action"));
    // APC that is not Kitty: ignored
    g.apc_start();
    g.apc_put(b"Xhello");
    g.apc_end(&mut s);
    // cancelled: nothing
    let n = s.replies.len();
    g.apc_start();
    g.apc_put(b"Gi=1,a=q,s=1,v=1,f=24;AAAA");
    g.apc_cancel();
    assert_eq!(s.replies.len(), n);
}

#[test]
fn suppression_abandonne_un_chargement_inacheve() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, "i=1,s=1,v=1,m=1;AAAA");
    assert!(g.core.kitty.is_loading());
    apc(&mut g, &mut s, "a=d");
    assert!(!g.core.kitty.is_loading());
}

#[test]
fn suppression_des_cadres_d_animation() {
    let (mut g, mut s) = setup();
    apc(&mut g, &mut s, &format!("i=1,s=2,v=2;{}", px(4)));
    apc(&mut g, &mut s, &format!("a=f,i=1,s=1,v=1;{}", px(1)));
    assert_eq!(g.core.store.get(1).unwrap().frames.len(), 2);
    apc(&mut g, &mut s, "a=d,d=f");
    assert_eq!(g.core.store.get(1).unwrap().frames.len(), 1);
    assert_eq!(g.core.store.total_bytes(), 16);
}
