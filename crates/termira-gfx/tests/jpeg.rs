//! Baseline JPEG decoding against files produced by libjpeg (`cjpeg`): 12x16 red | 12x16 blue.

use termira_gfx::background;
use termira_gfx::jpeg::{decode, dimensions, JpegLimits};
use termira_gfx::GfxError;

fn near(p: [u8; 4], want: [u8; 3], tol: i32) -> bool {
    (0..3).all(|c| (p[c] as i32 - want[c] as i32).abs() <= tol)
}

fn check_colors(data: &[u8], tol: i32) {
    let img = decode(data, &JpegLimits::default()).unwrap();
    assert_eq!((img.width, img.height), (24, 16));
    assert!(near(img.pixel(3, 8), [0xe0, 0x20, 0x20], tol), "left {:?}", img.pixel(3, 8));
    assert!(near(img.pixel(20, 8), [0x20, 0x40, 0xe0], tol), "right {:?}", img.pixel(20, 8));
}

#[test]
fn ycbcr_420() {
    let d = include_bytes!("data/c420.jpg");
    assert_eq!(dimensions(d), Some((24, 16)));
    check_colors(d, 12);
}

#[test]
fn ycbcr_444_avec_intervalle_de_redemarrage() {
    check_colors(include_bytes!("data/c444.jpg"), 10);
}

#[test]
fn niveaux_de_gris() {
    let img = decode(include_bytes!("data/g.jpg"), &JpegLimits::default()).unwrap();
    let (l, r) = (img.pixel(3, 8), img.pixel(20, 8));
    assert!(l[0] == l[1] && l[1] == l[2] && r[0] == r[2]);
    assert!(l[0] > r[0], "red is brighter than blue in luma");
}

#[test]
fn progressif_refuse_proprement() {
    assert!(matches!(decode(include_bytes!("data/p.jpg"), &JpegLimits::default()), Err(GfxError::Unsupported(_))));
}

#[test]
fn donnees_corrompues_sans_panique() {
    let d = include_bytes!("data/c420.jpg");
    for cut in [10, 100, 200, 400, d.len() - 5] {
        let _ = decode(&d[..cut], &JpegLimits::default());
    }
    let mut x = d.to_vec();
    for i in (300..x.len()).step_by(7) {
        x[i] ^= 0x5a;
    }
    let _ = decode(&x, &JpegLimits::default());
}

#[test]
fn le_decodeur_commun_reconnait_le_jpeg() {
    let img = background::decode(include_bytes!("data/c420.jpg")).unwrap();
    assert_eq!(img.width, 24);
}
