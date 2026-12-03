//! Full walks of the state machine, from the point of view of a client (the program running in the terminal).

use std::fs;
use std::path::{Path, PathBuf};

use termira_gfx::base64;
use termira_xfer::sha256::{hex, sha256};
use termira_xfer::wire::{parse, Action, Class, Command, Reply};
use termira_xfer::zlib::StoredZlib;
use termira_xfer::{Policy, Transfer};

fn home(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("trxfer-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::canonicalize(&d).unwrap()
}

fn b64(s: &str) -> String {
    base64::encode(s.as_bytes())
}

fn cmd(body: &str) -> Command {
    parse(body).unwrap_or_else(|| panic!("invalid command: {body}"))
}

fn transfer(h: &Path) -> Transfer {
    Transfer::new(Policy::new(h, &[]), None)
}

fn status_of(r: &Reply) -> String {
    r.status.clone().unwrap_or_default()
}

fn statuses(rs: &[Reply]) -> Vec<String> {
    rs.iter().filter(|r| r.action == Action::Status).map(status_of).collect()
}

/// Starts a send session and approves it.
fn start_send(t: &mut Transfer, id: &str, extra: &str) {
    let o = t.handle(cmd(&format!("ac=send;id={id}{extra}")));
    assert!(o.ask.is_some(), "an approval request is expected");
    assert!(o.replies.is_empty());
    let o = t.answer(true);
    assert_eq!(statuses(&o.replies), ["OK"]);
}

fn data_cmd(id: &str, fid: &str, end: bool, bytes: &[u8]) -> Command {
    cmd(&format!("ac={};id={id};fid={fid};d={}", if end { "end_data" } else { "data" }, base64::encode(bytes)))
}

#[test]
fn envoi_complet_dossier_et_fichier_avec_dates_et_permissions() {
    let h = home("send");
    let mut t = transfer(&h);
    start_send(&mut t, "s1", "");
    let dir = format!("{}/projet", h.display());
    let o = t.handle(cmd(&format!("ac=file;id=s1;fid=d1;ft=directory;n={};prm=493", b64(&dir))));
    assert_eq!(statuses(&o.replies), ["OK"]);
    let target = format!("{dir}/notes.txt");
    let o = t.handle(cmd(&format!("ac=file;id=s1;fid=f1;n={};mod=1700000000000000000;prm=420", b64(&target))));
    assert_eq!(statuses(&o.replies), ["STARTED"]);
    let o = t.handle(data_cmd("s1", "f1", false, b"bonjour "));
    assert_eq!(statuses(&o.replies), ["PROGRESS"]);
    assert_eq!(o.replies[0].size, Some(8));
    // Before `finish`, the destination does not exist: the data is in a neighboring temporary file.
    assert!(!Path::new(&target).exists());
    let o = t.handle(data_cmd("s1", "f1", true, b"le monde"));
    assert_eq!(statuses(&o.replies), ["OK"]);
    assert_eq!(o.replies[0].size, Some(16));
    assert!(!Path::new(&target).exists(), "still nothing before finish");
    let o = t.handle(cmd("ac=finish;id=s1"));
    assert!(o.replies.is_empty(), "no reply on success");
    assert_eq!(fs::read_to_string(&target).unwrap(), "bonjour le monde");
    let md = fs::metadata(&target).unwrap();
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&md.permissions()) & 0o777, 0o644);
    assert_eq!(md.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_700_000_000);
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&dir).unwrap().permissions()) & 0o777, 0o755);
    assert!(t.take_notice().unwrap().contains("1 file"));
    // No temporary file remains.
    let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["notes.txt"]);
    assert!(!t.busy());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn envoi_compresse_en_zlib() {
    let h = home("zlib");
    let mut t = transfer(&h);
    start_send(&mut t, "z", "");
    let target = format!("{}/c.bin", h.display());
    t.handle(cmd(&format!("ac=file;id=z;fid=f;n={};zip=zlib", b64(&target))));
    let payload: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
    let mut z = StoredZlib::default();
    let mut wire = Vec::new();
    for ch in payload.chunks(4000) {
        wire.extend(z.push(ch));
    }
    wire.extend(z.finish());
    let pieces: Vec<&[u8]> = wire.chunks(4096).collect();
    for (i, p) in pieces.iter().enumerate() {
        t.handle(data_cmd("z", "f", i + 1 == pieces.len(), p));
    }
    t.handle(cmd("ac=finish;id=z"));
    assert_eq!(fs::read(&target).unwrap(), payload);
    // Invalid stream: error, nothing is placed.
    start_send(&mut t, "z2", "");
    let bad = format!("{}/bad.bin", h.display());
    t.handle(cmd(&format!("ac=file;id=z2;fid=f;n={};zip=zlib", b64(&bad))));
    let o = t.handle(data_cmd("z2", "f", true, b"not zlib"));
    assert!(status_of(&o.replies[0]).starts_with("EINVAL"), "{:?}", o.replies);
    t.handle(cmd("ac=finish;id=z2"));
    assert!(!Path::new(&bad).exists());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn refus_de_l_utilisateur_ne_cree_rien() {
    let h = home("refus");
    let mut t = transfer(&h);
    let o = t.handle(cmd("ac=send;id=r"));
    assert!(o.ask.unwrap().contains("send files"));
    let o = t.answer(false);
    assert_eq!(statuses(&o.replies), ["EPERM:User refused the transfer"]);
    assert!(!t.busy());
    // The following commands have no effect.
    let o = t.handle(cmd(&format!("ac=file;id=r;fid=f;n={}", b64(&format!("{}/x", h.display())))));
    assert!(o.replies.is_empty());
    assert_eq!(fs::read_dir(&h).unwrap().count(), 0);
    let _ = fs::remove_dir_all(h);
}

#[test]
fn toute_commande_avant_l_accord_abandonne_la_session() {
    let h = home("avant");
    let mut t = transfer(&h);
    t.handle(cmd("ac=send;id=a"));
    t.handle(cmd(&format!("ac=file;id=a;fid=f;n={}", b64(&format!("{}/x", h.display())))));
    assert!(!t.busy(), "session abandoned");
    // A user reply arriving afterwards revives nothing.
    assert!(t.answer(true).replies.is_empty());
    assert_eq!(fs::read_dir(&h).unwrap().count(), 0);
    let _ = fs::remove_dir_all(h);
}

#[test]
fn mot_de_passe_prepartage() {
    let h = home("pw");
    let mut t = Transfer::new(Policy::new(&h, &[]), Some("mypassword".into()));
    let good = format!("sha256:{}", hex(&sha256(b"s;mypassword")));
    let o = t.handle(cmd(&format!("ac=send;id=s;pw={}", base64::encode(good.as_bytes()))));
    assert!(o.ask.is_none(), "valid password: no request");
    assert_eq!(statuses(&o.replies), ["OK"]);
    t.reset();
    // Wrong password, or tied to another session: the approval request remains.
    let bad = format!("sha256:{}", hex(&sha256(b"autre;mypassword")));
    let o = t.handle(cmd(&format!("ac=send;id=s;pw={}", base64::encode(bad.as_bytes()))));
    assert!(o.ask.is_some());
    t.reset();
    // With no password configured, a `bypass` does nothing.
    let mut t2 = transfer(&h);
    let o = t2.handle(cmd(&format!("ac=send;id=s;pw={}", base64::encode(good.as_bytes()))));
    assert!(o.ask.is_some());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn chemins_interdits_sont_refuses_fichier_par_fichier() {
    let h = home("chemins");
    let mut t = transfer(&h);
    start_send(&mut t, "p", "");
    for (fid, name, code) in [
        ("a", "/etc/trxfer-test-forbidden", "EPERM"),
        ("b", "~/../evade", "EPERM"),
        ("c", "relatif/x", "EINVAL"),
        ("d", "/usr/local/x", "EPERM"),
    ] {
        let o = t.handle(cmd(&format!("ac=file;id=p;fid={fid};n={}", b64(name))));
        let st = statuses(&o.replies);
        assert!(st[0].starts_with(code), "{name}: {st:?}");
        assert_eq!(o.replies[0].file_id.as_deref(), Some(fid));
    }
    assert!(!Path::new("/etc/trxfer-test-forbidden").exists());
    // Symbolic link to /usr in the home directory: writing through it is refused.
    std::os::unix::fs::symlink("/usr", h.join("lien")).unwrap();
    let o = t.handle(cmd(&format!("ac=file;id=p;fid=e;n={}", b64(&format!("{}/lien/x", h.display())))));
    assert!(statuses(&o.replies)[0].starts_with("EPERM"));
    // Links on send: not supported.
    let o = t.handle(cmd(&format!("ac=file;id=p;fid=g;ft=symlink;n={}", b64(&format!("{}/l2", h.display())))));
    assert!(statuses(&o.replies)[0].starts_with("EINVAL"));
    // A destination that is a directory.
    fs::create_dir(h.join("dossier")).unwrap();
    let o = t.handle(cmd(&format!("ac=file;id=p;fid=h;n={}", b64(&format!("{}/dossier", h.display())))));
    assert!(statuses(&o.replies)[0].starts_with("EISDIR"));
    // File identifier already taken.
    t.handle(cmd(&format!("ac=file;id=p;fid=z;n={}", b64(&format!("{}/ok", h.display())))));
    let o = t.handle(cmd(&format!("ac=file;id=p;fid=z;n={}", b64(&format!("{}/ok2", h.display())))));
    assert!(statuses(&o.replies)[0].starts_with("EINVAL"));
    t.reset();
    let _ = fs::remove_dir_all(h);
}

#[test]
fn un_fichier_existant_n_est_remplace_qu_au_finish() {
    let h = home("existant");
    let target = h.join("a.txt");
    fs::write(&target, "ancien").unwrap();
    let mut t = transfer(&h);
    start_send(&mut t, "e", "");
    t.handle(cmd(&format!("ac=file;id=e;fid=f;n={}", b64(&target.display().to_string()))));
    t.handle(data_cmd("e", "f", true, b"nouveau"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "ancien");
    // Cancellation: the old contents stay, the temporary file disappears.
    let o = t.handle(cmd("ac=cancel;id=e"));
    assert_eq!(statuses(&o.replies), ["CANCELED"]);
    assert_eq!(fs::read_to_string(&target).unwrap(), "ancien");
    assert_eq!(fs::read_dir(&h).unwrap().count(), 1, "no temporary file");
    // Second attempt, carried through to the end.
    start_send(&mut t, "e2", "");
    t.handle(cmd(&format!("ac=file;id=e2;fid=f;n={}", b64(&target.display().to_string()))));
    t.handle(data_cmd("e2", "f", true, b"nouveau"));
    t.handle(cmd("ac=finish;id=e2"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "nouveau");
    let _ = fs::remove_dir_all(h);
}

#[test]
fn fichier_incomplet_au_finish_est_signale_et_nettoye() {
    let h = home("incomplet");
    let mut t = transfer(&h);
    start_send(&mut t, "i", "");
    let target = h.join("moitie.txt");
    t.handle(cmd(&format!("ac=file;id=i;fid=f;n={}", b64(&target.display().to_string()))));
    t.handle(data_cmd("i", "f", false, b"debut"));
    let o = t.handle(cmd("ac=finish;id=i"));
    assert!(status_of(&o.replies[0]).starts_with("EIO") && status_of(&o.replies[0]).contains("incomplete"), "{:?}", o.replies);
    assert!(!target.exists());
    assert_eq!(fs::read_dir(&h).unwrap().count(), 0);
    let _ = fs::remove_dir_all(h);
}

#[test]
fn les_donnees_d_un_fichier_non_demarre_sont_ignorees() {
    let h = home("nonstart");
    let mut t = transfer(&h);
    start_send(&mut t, "n", "");
    let o = t.handle(data_cmd("n", "inconnu", false, b"x"));
    assert!(o.replies.is_empty());
    // Refused by the policy: STARTED did not happen, the data that follows is ignored.
    t.handle(cmd(&format!("ac=file;id=n;fid=f;n={}", b64("/etc/x"))));
    assert!(t.handle(data_cmd("n", "f", true, b"x")).replies.is_empty());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn quiet_supprime_les_acquittements_puis_les_erreurs() {
    let h = home("quiet");
    // quiet=1: no more acknowledgements, errors remain.
    let mut t = transfer(&h);
    let o = t.handle(cmd("ac=send;id=q;q=1"));
    assert!(o.ask.is_some());
    assert!(t.answer(true).replies.is_empty(), "OK dropped");
    let o = t.handle(cmd(&format!("ac=file;id=q;fid=f;n={}", b64(&format!("{}/q.txt", h.display())))));
    assert!(o.replies.is_empty(), "STARTED dropped");
    let o = t.handle(data_cmd("q", "f", false, b"x"));
    assert!(o.replies.is_empty(), "PROGRESS dropped");
    let o = t.handle(cmd(&format!("ac=file;id=q;fid=g;n={}", b64("/etc/x"))));
    assert_eq!(o.replies.len(), 1, "errors remain at quiet=1");
    t.reset();
    // quiet=2: errors too.
    let mut t = transfer(&h);
    t.handle(cmd("ac=send;id=q2;q=2"));
    t.answer(true);
    let o = t.handle(cmd(&format!("ac=file;id=q2;fid=g;n={}", b64("/etc/x"))));
    assert!(o.replies.is_empty());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn une_nouvelle_session_remplace_l_ancienne_et_les_autres_identifiants_sont_ignores() {
    let h = home("ids");
    let mut t = transfer(&h);
    start_send(&mut t, "un", "");
    let o = t.handle(cmd(&format!("ac=file;id=autre;fid=f;n={}", b64(&format!("{}/x", h.display())))));
    assert!(o.replies.is_empty(), "different identifier: ignored");
    // A new `send`: the old session is abandoned and approval is requested again.
    let o = t.handle(cmd("ac=send;id=deux"));
    assert!(o.ask.is_some());
    t.reset();
    let _ = fs::remove_dir_all(h);
}

// ---------- receive: the program reads from us ----------

fn start_receive(t: &mut Transfer, id: &str, paths: &[(&str, String)]) -> termira_xfer::Output {
    let o = t.handle(cmd(&format!("ac=receive;id={id};sz={}", paths.len())));
    assert!(o.ask.is_none());
    let mut last = termira_xfer::Output::default();
    for (fid, name) in paths {
        last = t.handle(cmd(&format!("ac=file;id={id};fid={fid};n={}", b64(name))));
    }
    last
}

fn drain(t: &mut Transfer) -> Vec<Reply> {
    let mut all = Vec::new();
    while t.wants_pump() {
        all.extend(t.pump(8));
    }
    all
}

#[test]
fn reception_liste_recursive_puis_donnees() {
    let h = home("recv");
    fs::create_dir_all(h.join("src/sous")).unwrap();
    fs::write(h.join("src/a.txt"), "alpha").unwrap();
    fs::write(h.join("src/sous/b.bin"), vec![7u8; 9000]).unwrap();
    std::os::unix::fs::symlink("a.txt", h.join("src/lien")).unwrap();
    let mut t = transfer(&h);
    let o = start_receive(&mut t, "r", &[("f1", format!("{}/src", h.display()))]);
    let ask = o.ask.expect("approval request");
    assert!(ask.contains("read these paths") && ask.contains("src"), "{ask}");
    let o = t.answer(true);
    let files: Vec<&Reply> = o.replies.iter().filter(|r| r.action == Action::File).collect();
    assert_eq!(files.len(), 5, "src, a.txt, lien, sous, sous/b.bin");
    assert!(files.iter().all(|r| r.file_id.as_deref() == Some("f1")), "the client's fid is repeated");
    let root = files[0];
    assert_eq!((root.file_type, root.parent.clone()), (Some(termira_xfer::wire::FileType::Directory), None));
    let a = files.iter().find(|r| r.name.as_deref().unwrap().ends_with("a.txt")).unwrap();
    assert_eq!((a.size, a.parent.clone()), (Some(5), root.status.clone()), "parent = the directory's real identifier");
    let l = files.iter().find(|r| r.name.as_deref().unwrap().ends_with("lien")).unwrap();
    assert_eq!(l.file_type, Some(termira_xfer::wire::FileType::Symlink));
    assert_eq!(l.data.as_deref(), Some(&b"a.txt"[..]), "the link is announced as a link, with its target");
    let ok = o.replies.last().unwrap();
    assert_eq!((status_of(ok), ok.name.clone()), ("OK".to_string(), Some(h.display().to_string())));
    // Data of b.bin: several chunks, the last one in end_data.
    let big = files.iter().find(|r| r.name.as_deref().unwrap().ends_with("b.bin")).unwrap();
    t.handle(cmd(&format!("ac=file;id=r;fid=g;n={}", b64(big.name.as_deref().unwrap()))));
    let data = drain(&mut t);
    assert!(data.iter().all(|r| r.file_id.as_deref() == Some("g") && r.data.as_ref().unwrap().len() <= 4096));
    assert_eq!(data.iter().filter(|r| r.action == Action::EndData).count(), 1);
    assert_eq!(data.last().unwrap().action, Action::EndData);
    let bytes: Vec<u8> = data.iter().flat_map(|r| r.data.clone().unwrap()).collect();
    assert_eq!(bytes, vec![7u8; 9000]);
    t.handle(cmd("ac=finish;id=r"));
    assert!(!t.busy());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn reception_morceaux_aux_limites_et_zlib() {
    let h = home("recv2");
    for (n, label) in [(0usize, "vide"), (4095, "4095"), (4096, "4096"), (4097, "4097"), (8192, "8192")] {
        let content: Vec<u8> = (0..n).map(|i| (i * 7 % 256) as u8).collect();
        let path = h.join(format!("f{label}"));
        fs::write(&path, &content).unwrap();
        for comp in ["", ";zip=zlib"] {
            let mut t = transfer(&h);
            start_receive(&mut t, "c", &[("a", path.display().to_string())]);
            t.answer(true);
            t.handle(cmd(&format!("ac=file;id=c;fid=b;n={}{comp}", b64(&path.display().to_string()))));
            let data = drain(&mut t);
            assert!(data.iter().all(|r| r.data.as_ref().unwrap().len() <= 4096), "{label}{comp}");
            let wire: Vec<u8> = data.iter().flat_map(|r| r.data.clone().unwrap()).collect();
            let got = if comp.is_empty() { wire } else { termira_gfx::inflate::zlib_decompress(&wire, 1 << 24).expect("valid zlib") };
            assert_eq!(got, content, "{label}{comp}");
            assert_eq!(data.last().unwrap().action, Action::EndData, "{label}{comp}");
        }
    }
    let _ = fs::remove_dir_all(h);
}

#[test]
fn reception_refus_et_chemins_hors_politique() {
    let h = home("recv3");
    fs::write(h.join("a"), "x").unwrap();
    let mut t = transfer(&h);
    start_receive(&mut t, "d", &[("f", h.join("a").display().to_string())]);
    let o = t.answer(false);
    assert_eq!(statuses(&o.replies), ["EPERM:User refused the transfer"]);
    assert!(!t.busy());
    // Forbidden or missing paths: one error per path, with the client's fid, then OK.
    let mut t = transfer(&h);
    start_receive(&mut t, "e", &[("p1", "/etc/passwd".into()), ("p2", format!("{}/absent", h.display())), ("p3", "~/../x".into())]);
    let o = t.answer(true);
    let st = statuses(&o.replies);
    assert!(st[0].starts_with("EPERM") && st[1].starts_with("ENOENT") && st[2].starts_with("EPERM") && st[3] == "OK", "{st:?}");
    assert_eq!(o.replies[0].file_id.as_deref(), Some("p1"));
    assert!(o.replies.iter().all(|r| r.action != Action::File));
    // Data requested for a path that was not announced: refused.
    t.handle(cmd(&format!("ac=file;id=e;fid=x;n={}", b64("/etc/passwd"))));
    assert!(!t.wants_pump());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn reception_ne_donne_pas_les_donnees_des_dossiers_liens_ni_deltas() {
    let h = home("recv4");
    fs::create_dir(h.join("d")).unwrap();
    fs::write(h.join("d/f"), "contenu").unwrap();
    std::os::unix::fs::symlink("f", h.join("d/l")).unwrap();
    let mut t = transfer(&h);
    start_receive(&mut t, "g", &[("a", h.join("d").display().to_string())]);
    t.answer(true);
    for (path, want) in [(h.join("d"), "EINVAL"), (h.join("d/l"), "EINVAL")] {
        let o = t.handle(cmd(&format!("ac=file;id=g;fid=z;n={}", b64(&path.display().to_string()))));
        assert!(statuses(&o.replies)[0].starts_with(want), "{path:?}");
    }
    let o = t.handle(cmd(&format!("ac=file;id=g;fid=z;tt=rsync;n={}", b64(&h.join("d/f").display().to_string()))));
    assert!(statuses(&o.replies)[0].contains("rsync"));
    assert!(!t.wants_pump());
    // The regular file does go through.
    t.handle(cmd(&format!("ac=file;id=g;fid=y;n={}", b64(&h.join("d/f").display().to_string()))));
    assert_eq!(drain(&mut t).iter().flat_map(|r| r.data.clone().unwrap()).collect::<Vec<u8>>(), b"contenu");
    let _ = fs::remove_dir_all(h);
}

#[test]
fn reception_avec_mot_de_passe_saute_la_demande() {
    let h = home("recv5");
    fs::write(h.join("a"), "x").unwrap();
    let mut t = Transfer::new(Policy::new(&h, &[]), Some("secret".into()));
    let pw = base64::encode(format!("sha256:{}", hex(&sha256(b"p;secret"))).as_bytes());
    t.handle(cmd(&format!("ac=receive;id=p;sz=1;pw={pw}")));
    let o = t.handle(cmd(&format!("ac=file;id=p;fid=f;n={}", b64(&h.join("a").display().to_string()))));
    assert!(o.ask.is_none());
    assert_eq!(statuses(&o.replies).last().map(String::as_str), Some("OK"));
    let _ = fs::remove_dir_all(h);
}

#[test]
fn annulation_en_pleine_lecture() {
    let h = home("recv6");
    fs::write(h.join("grand"), vec![1u8; 50_000]).unwrap();
    let mut t = transfer(&h);
    start_receive(&mut t, "k", &[("a", h.join("grand").display().to_string())]);
    t.answer(true);
    t.handle(cmd(&format!("ac=file;id=k;fid=b;n={}", b64(&h.join("grand").display().to_string()))));
    assert_eq!(t.pump(2).len(), 2);
    let o = t.handle(cmd("ac=cancel;id=k"));
    assert_eq!(statuses(&o.replies), ["CANCELED"]);
    assert!(!t.wants_pump() && !t.busy());
    let _ = fs::remove_dir_all(h);
}

#[test]
fn nombre_de_chemins_invalide() {
    let h = home("recv7");
    let mut t = transfer(&h);
    let o = t.handle(cmd("ac=receive;id=n;sz=0"));
    assert!(statuses(&o.replies)[0].starts_with("EINVAL"));
    let o = t.handle(cmd("ac=receive;id=n2"));
    assert!(statuses(&o.replies)[0].starts_with("EINVAL"));
    let _ = fs::remove_dir_all(h);
}

#[test]
fn classes_de_reponses() {
    // Data is never dropped by `quiet`.
    let h = home("classes");
    fs::write(h.join("a"), "x").unwrap();
    let mut t = transfer(&h);
    t.handle(cmd("ac=receive;id=c;sz=1;q=2"));
    t.handle(cmd(&format!("ac=file;id=c;fid=f;n={}", b64(&h.join("a").display().to_string()))));
    let o = t.answer(true);
    assert!(o.replies.iter().all(|r| r.class == Class::Data), "quiet=2 keeps the file lists: {:?}", o.replies.iter().map(|r| r.class).collect::<Vec<_>>());
    let _ = fs::remove_dir_all(h);
}
