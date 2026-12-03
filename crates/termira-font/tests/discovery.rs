//! Font discovery: directory walk and fc-match fallback.

use std::path::Path;
use termira_font::discover::{best_match, fc_match, locate, read_infos, scan_dirs};
use termira_font::Query;

const JB: &str = "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf";

#[test]
fn lecture_partielle_d_un_fichier() {
    if !Path::new(JB).exists() {
        return;
    }
    let infos = read_infos(Path::new(JB)).unwrap();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0].names.family, "JetBrains Mono");
    assert!(infos[0].monospaced);
    assert_eq!(infos[0].weight, 400);
    assert!(!infos[0].italic);
}

#[test]
fn parcours_et_choix() {
    if !Path::new(JB).exists() {
        return;
    }
    let infos = scan_dirs(&[Path::new("/usr/share/fonts/TTF").to_path_buf()]);
    let q = Query { family: "JetBrains Mono", weight: 700, italic: true };
    let i = best_match(&infos, &q).expect("JetBrains Mono not found");
    assert!(i.italic && i.weight >= 600, "{i:?}");
    assert!(locate(&Query { family: "JetBrains Mono", weight: 400, italic: false }).is_some());
}

#[test]
fn repli_fc_match_facultatif() {
    // Without fc-match installed, the function simply returns None.
    if let Some(i) = fc_match(&Query { family: "monospace", weight: 400, italic: false }) {
        assert!(i.path.exists());
    }
}
