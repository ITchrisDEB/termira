//! In-tree deterministic fuzzer: the same targets as `fuzz/` (cargo-fuzz), run with several
//! fixed seeds and several thousand iterations, so they can be replayed anywhere without nightly.

use termira_conformance::fuzz::{self, Alea};

const GRAINES: [u64; 6] = [0x9E37_79B9_7F4A_7C15, 0xDEAD_BEEF_CAFE_F00D, 1, 42, 0x0123_4567_89AB_CDEF, 0xFFFF_FFFF_0000_0001];

fn boucle(iterations: usize, max: usize, cible: fn(&[u8])) {
    for g in GRAINES {
        let mut r = Alea(g);
        for _ in 0..iterations {
            let len = 1 + r.sous(max);
            let d = fuzz::entree(&mut r, len);
            cible(&d);
        }
    }
}

#[test]
fn parseur_vt() {
    boucle(3000, 600, fuzz::parseur_vt);
}

#[test]
fn flux_complet_avec_redimensionnements() {
    boucle(1500, 800, fuzz::flux_complet);
}

#[test]
fn osc_52_8_133() {
    boucle(1500, 200, fuzz::osc_52_8_133);
}

#[test]
fn base64() {
    boucle(4000, 120, fuzz::base64);
}

#[test]
fn minire() {
    boucle(3000, 80, fuzz::minire);
}

#[test]
fn modeles_de_titres() {
    boucle(5000, 120, fuzz::modeles);
}

#[test]
fn corpus_de_depart_rejoue() {
    // Replays each file of the fuzz/corpus/* corpus on the matching target.
    let racine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus");
    type Cible = fn(&[u8]);
    let cibles: [(&str, Cible); 11] = [
        ("parseur_vt", fuzz::parseur_vt),
        ("flux_complet", fuzz::flux_complet),
        ("osc_52_8_133", fuzz::osc_52_8_133),
        ("base64", fuzz::base64),
        ("minire", fuzz::minire),
        ("tmux_controle", fuzz::tmux_controle),
        ("transfert", fuzz::transfert),
        ("mux_cadres", fuzz::mux_cadres),
        ("graphiques", fuzz::graphiques),
        ("toml_json", fuzz::toml_json),
        ("modeles", fuzz::modeles),
    ];
    for (nom, f) in cibles {
        let dir = racine.join(nom);
        let entrees = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("corpus {dir:?} : {e}"));
        let mut n = 0;
        for e in entrees {
            f(&std::fs::read(e.unwrap().path()).unwrap());
            n += 1;
        }
        assert!(n > 0, "empty corpus for {nom}");
    }
}
