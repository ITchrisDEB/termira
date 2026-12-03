//! Terminal replies: DA1, DA2, DSR 5/6, DECXCPR, DECRQM (ANSI and DEC), XTVERSION,
//! OSC 10/11/12 color requests, CSI 18 t size report.
//! References: DEC STD 070, ECMA-48 §8.3.35 (DA) and §8.3.35 (DSR), xterm ctlseqs.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;

fn t() -> T {
    T::new(20, 6)
}

fn rep(entree: &str) -> String {
    let mut t = t();
    t.feed(entree);
    t.reply()
}

#[test]
fn da1_forme_csi_point_interrogation_liste_c() {
    let r = rep("\x1b[c");
    assert!(r.starts_with("\x1b[?") && r.ends_with('c'), "received {r:?}");
    let corps = &r[3..r.len() - 1];
    assert!(!corps.is_empty() && corps.split(';').all(|p| p.parse::<u16>().is_ok()), "received {r:?}");
}

#[test]
fn da1_param_zero_et_esc_z_equivalents() {
    let a = rep("\x1b[c");
    assert_eq!(rep("\x1b[0c"), a);
    assert_eq!(rep("\x1bZ"), a);
}

#[test]
fn da1_param_non_nul_est_ignore() {
    assert_eq!(rep("\x1b[1c"), "");
}

#[test]
fn da1_annonce_une_classe_vt100_ou_plus() {
    // The first parameter is the class: 1 (VT100), 6 (VT102), 62..65 (VT2xx..VT5xx).
    let r = rep("\x1b[c");
    let classe: u16 = r[3..r.len() - 1].split(';').next().unwrap().parse().unwrap();
    assert!([1, 6, 62, 63, 64, 65].contains(&classe), "classe {classe}");
}

#[test]
fn da2_forme_csi_superieur_pp_pv_pc() {
    let r = rep("\x1b[>c");
    assert!(r.starts_with("\x1b[>") && r.ends_with('c'), "received {r:?}");
    let corps = &r[3..r.len() - 1];
    let champs: Vec<_> = corps.split(';').collect();
    assert_eq!(champs.len(), 3, "received {r:?}");
    assert!(champs.iter().all(|c| c.parse::<u32>().is_ok()));
}

#[test]
fn da2_param_zero_equivalent() {
    assert_eq!(rep("\x1b[>0c"), rep("\x1b[>c"));
}

#[test]
fn dsr5_terminal_ok() {
    assert_eq!(rep("\x1b[5n"), "\x1b[0n");
}

#[test]
fn dsr6_position_du_curseur_1_base() {
    assert_eq!(rep("\x1b[3;7H\x1b[6n"), "\x1b[3;7R");
    assert_eq!(rep("\x1b[6n"), "\x1b[1;1R");
}

#[test]
fn dsr6_apres_ecriture_en_derniere_colonne() {
    // Cursor pending wrap: it is reported on the last column.
    assert_eq!(rep("\x1b[1;1H01234567890123456789\x1b[6n"), "\x1b[1;20R");
}

#[test]
// [xterm 411 observed] CPR 2;2 observed
fn dsr6_est_relatif_a_la_region_sous_decom() {
    assert_eq!(rep("\x1b[3;5r\x1b[?6h\x1b[2;2H\x1b[6n"), "\x1b[2;2R");
}

#[test]
fn dsr_inconnu_ne_repond_pas() {
    assert_eq!(rep("\x1b[99n"), "");
}

#[test]
// [xterm 411 observed] xterm 411 reply: ESC [ ? 2;3;1 R
fn decxcpr_rapport_etendu_de_position() {
    // xterm: CSI ? 6 n -> CSI ? Pl ; Pc ; Pp R (Pp = page number).
    let r = rep("\x1b[2;3H\x1b[?6n");
    assert!(r.starts_with("\x1b[?2;3") && r.ends_with('R'), "received {r:?}");
}

#[test]
fn decrqm_dec_mode_actif_vaut_1() {
    assert_eq!(rep("\x1b[?7$p"), "\x1b[?7;1$y"); // DECAWM active by default
    assert_eq!(rep("\x1b[?25$p"), "\x1b[?25;1$y"); // DECTCEM
}

#[test]
fn decrqm_dec_mode_inactif_vaut_2() {
    assert_eq!(rep("\x1b[?1$p"), "\x1b[?1;2$y"); // DECCKM
    assert_eq!(rep("\x1b[?6$p"), "\x1b[?6;2$y"); // DECOM
    assert_eq!(rep("\x1b[?2004$p"), "\x1b[?2004;2$y");
}

#[test]
fn decrqm_suit_les_changements() {
    assert_eq!(rep("\x1b[?7l\x1b[?7$p"), "\x1b[?7;2$y");
    assert_eq!(rep("\x1b[?1h\x1b[?1$p"), "\x1b[?1;1$y");
    assert_eq!(rep("\x1b[?1049h\x1b[?1049$p"), "\x1b[?1049;1$y");
    assert_eq!(rep("\x1b[?2004h\x1b[?2004$p"), "\x1b[?2004;1$y");
    assert_eq!(rep("\x1b[?25l\x1b[?25$p"), "\x1b[?25;2$y");
    assert_eq!(rep("\x1b[?6h\x1b[?6$p"), "\x1b[?6;1$y");
}

#[test]
fn decrqm_mode_inconnu_vaut_0() {
    assert_eq!(rep("\x1b[?9999$p"), "\x1b[?9999;0$y");
}

#[test]
fn decrqm_ansi_irm_et_lnm() {
    assert_eq!(rep("\x1b[4$p"), "\x1b[4;2$y");
    assert_eq!(rep("\x1b[4h\x1b[4$p"), "\x1b[4;1$y");
    assert_eq!(rep("\x1b[20$p"), "\x1b[20;2$y");
    assert_eq!(rep("\x1b[20h\x1b[20$p"), "\x1b[20;1$y");
}

#[test]
fn decrqm_ansi_mode_inconnu_vaut_0() {
    assert_eq!(rep("\x1b[99$p"), "\x1b[99;0$y");
}

#[test]
fn decrqm_2026_reconnu() {
    // xterm/kitty: synchronized output is a known mode (value 1 or 2, never 0).
    let r = rep("\x1b[?2026$p");
    assert!(r == "\x1b[?2026;2$y" || r == "\x1b[?2026;1$y", "received {r:?}");
}

#[test]
fn decrqm_modes_souris_connus() {
    assert_eq!(rep("\x1b[?1000$p"), "\x1b[?1000;2$y");
    assert_eq!(rep("\x1b[?1006h\x1b[?1006$p"), "\x1b[?1006;1$y");
}

#[test]
fn decrqm_modes_47_et_1047_reconnus() {
    assert_eq!(rep("\x1b[?47$p"), "\x1b[?47;2$y");
    assert_eq!(rep("\x1b[?1047$p"), "\x1b[?1047;2$y");
}

#[test]
// [xterm 411 observed] xterm 411 reply: DCS > bar XTerm(411) ST
fn xtversion_repond_par_une_chaine_dcs() {
    // xterm ctlseqs: CSI > 0 q -> DCS > | text ST
    let r = rep("\x1b[>0q");
    assert!(r.starts_with("\x1bP>|") && r.ends_with("\x1b\\"), "received {r:?}");
}

#[test]
fn osc10_requete_couleur_de_premier_plan() {
    let r = rep("\x1b]10;?\x07");
    assert!(r.starts_with("\x1b]10;rgb:") && r.ends_with('\x07'), "received {r:?}");
    let triplet = &r["\x1b]10;rgb:".len()..r.len() - 1];
    let comp: Vec<_> = triplet.split('/').collect();
    assert_eq!(comp.len(), 3);
    assert!(comp.iter().all(|c| (1..=4).contains(&c.len()) && u16::from_str_radix(c, 16).is_ok()));
}

#[test]
fn osc11_requete_couleur_de_fond_avec_terminateur_st() {
    // The reply uses the same terminator as the request.
    let r = rep("\x1b]11;?\x1b\\");
    assert!(r.starts_with("\x1b]11;rgb:") && r.ends_with("\x1b\\"), "received {r:?}");
}

#[test]
fn osc11_requete_avec_bel_repond_avec_bel() {
    let r = rep("\x1b]11;?\x07");
    assert!(r.ends_with('\x07'), "received {r:?}");
}

#[test]
fn osc12_requete_couleur_du_curseur() {
    let r = rep("\x1b]12;?\x07");
    assert!(r.starts_with("\x1b]12;rgb:"), "received {r:?}");
}

#[test]
fn osc4_requete_de_palette() {
    let r = rep("\x1b]4;5;?\x07");
    assert!(r.starts_with("\x1b]4;5;rgb:") && r.ends_with('\x07'), "received {r:?}");
}

#[test]
fn csi_18_t_taille_en_caracteres() {
    assert_eq!(rep("\x1b[18t"), "\x1b[8;6;20t");
}

#[test]
fn requetes_coupees_en_morceaux_recoivent_une_seule_reponse() {
    let mut t = t();
    t.feed("\x1b[").feed("5").feed("n");
    assert_eq!(t.reply(), "\x1b[0n");
}

#[test]
fn plusieurs_requetes_repondent_dans_l_ordre() {
    assert_eq!(rep("\x1b[5n\x1b[6n"), "\x1b[0n\x1b[1;1R");
}

/// Found while running `vttest` (menu 6): DA1 announces Sixel (4); DA3 and DECREQTPARM had no reply.
#[test]
fn da1_annonce_le_sixel() {
    let r = rep("\x1b[c");
    assert!(r[3..r.len() - 1].split(';').any(|p| p == "4"), "received {r:?}");
}

#[test]
fn da3_repond_par_un_identifiant_decrptui() {
    assert_eq!(rep("\x1b[=c"), "\x1bP!|00000000\x1b\\");
}

#[test]
fn decreqtparm_repond_selon_l_argument() {
    assert_eq!(rep("\x1b[0x"), "\x1b[2;1;1;112;112;1;0x");
    assert_eq!(rep("\x1b[1x"), "\x1b[3;1;1;112;112;1;0x");
    assert_eq!(rep("\x1b[2x"), "");
}

/// Found by vttest (menu 11.1.1.1): VT220 private DSR with no reply.
#[test]
fn dsr_prives_imprimante_touches_et_clavier() {
    assert_eq!(rep("\x1b[?15n"), "\x1b[?13n");
    assert_eq!(rep("\x1b[?25n"), "\x1b[?20n");
    assert_eq!(rep("\x1b[?26n"), "\x1b[?27;1;0;0n");
    assert_eq!(rep("\x1b[?62n"), "\x1b[0*{");
    assert_eq!(rep("\x1b[?63;7n"), "\x1bP7!~0000\x1b\\");
    assert_eq!(rep("\x1b[?75n"), "\x1b[?70n");
    assert_eq!(rep("\x1b[?85n"), "\x1b[?83n");
    assert_eq!(rep("\x1b[?99n"), "");
}
