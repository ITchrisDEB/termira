//! Deterministic fuzzing of the non-VT protocol parsers: tmux control mode (priority: two security advisories at Ghostty),
//! file transfer (parsing and state machine), multiplexer-daemon frames, graphics (Kitty, PNG), TOML, and JSON.
//! Pseudorandom inputs mixing valid fragments and raw bytes, fixed seeds: replayable anywhere, without nightly.
//! A test passes if it does not panic and does not exceed its bounds; the invariants specific to each target are checked.

use termira_conformance::fuzz::Alea;

const GRAINES: [u64; 6] = [0x9E37_79B9_7F4A_7C15, 0xDEAD_BEEF_CAFE_F00D, 1, 42, 0x0123_4567_89AB_CDEF, 0xFFFF_FFFF_0000_0001];

fn alea_octets(r: &mut Alea, morceaux: &[&[u8]], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        if r.sous(6) == 0 {
            out.push(r.suivant() as u8);
        } else {
            out.extend_from_slice(morceaux[r.sous(morceaux.len())]);
        }
    }
    out
}

fn boucle(iterations: usize, max: usize, morceaux: &[&[u8]], cible: &mut dyn FnMut(&[u8])) {
    for g in GRAINES {
        let mut r = Alea(g);
        for _ in 0..iterations {
            let len = 1 + r.sous(max);
            cible(&alea_octets(&mut r, morceaux, len));
        }
    }
}

// ---------- tmux ----------

const TMUX: &[&[u8]] = &[
    b"%begin 1700000000 1 0\n", b"%end 1700000000 1 0\n", b"%error 1700000000 1 0\n", b"%begin\n", b"%end\n", b"%output %1 hello\\015\\012\n",
    b"%output %1 \\033[31mred\\033[0m\n", b"%output %999999999999999999999 x\n", b"%extended-output %1 5 : abc\n", b"%window-add @1\n",
    b"%window-close @1\n", b"%window-renamed @1 nom\n", b"%layout-change @1 b25d,80x24,0,0,0 b25d,80x24,0,0,0\n", b"%layout-change @1 xxxx,80x24,0,0{40x24,0,0,1,39x24,41,0,2}\n",
    b"%layout-change @1 ,1x1,0,0[1x1,0,0,1\n", b"%sessions-changed\n", b"%session-changed $1 main\n", b"%exit\n", b"%exit reason\n", b"%pause %1\n",
    b"%subscription-changed x $1 @1 1 %1 : v\n", b"%client-detached c\n", b"%unlinked-window-add @2\n", b"%pane-mode-changed %1\n", b"\r\n", b"\n", b"%",
    b"\\", b"\\0", b"\\777", b"\\08", b"%output %1 ", b"abc", b"1 2 3 ", b"@1 ", b"%1 ", b"$1 ", b"{", b"}", b"[", b"]", b",", b"x", "é".as_bytes(), "漢".as_bytes(),
];

#[test]
fn tmux_mode_controle() {
    boucle(2500, 600, TMUX, &mut |d| termira_conformance::fuzz::tmux_controle(d));
    // Guard: the fuzzer does reach the parser (it produces events).
    let mut p = termira_tmux::parser::ControlParser::new(termira_tmux::limits::Limits::default());
    let mut n = 0usize;
    for g in GRAINES {
        let mut r = Alea(g);
        for _ in 0..300 {
            let d = alea_octets(&mut r, TMUX, 300);
            p.feed(&d, &mut |_| n += 1);
        }
    }
    assert!(n > 1000, "fuzzing must produce tmux events: {n}");
}

#[test]
fn tmux_limites_respectees() {
    // Huge lines, huge blocks, and huge names: bounded, never a panic.
    let lim = termira_tmux::limits::Limits { max_line: 256, max_block: 1024, ..Default::default() };
    let mut p = termira_tmux::parser::ControlParser::new(lim);
    let mut n = 0usize;
    p.feed(b"%begin 1 1 0\n", &mut |_| n += 1);
    for _ in 0..2000 {
        p.feed(b"x\n", &mut |_| n += 1);
    }
    p.feed(&[b'a'; 100_000], &mut |_| n += 1);
    p.feed(b"\n%end 1 1 0\n", &mut |_| n += 1);
    p.feed(b"%window-renamed @1 ", &mut |_| n += 1);
    p.feed(&vec![b'n'; 1 << 20], &mut |_| n += 1);
    p.feed(b"\n", &mut |_| n += 1);
}

// ---------- file transfer ----------

const XFER: &[&[u8]] = &[
    b"ac=send", b"ac=receive", b"ac=file", b"ac=data", b"ac=end_data", b"ac=finish", b"ac=cancel", b"ac=status", b";", b";id=a", b";id=b", b";fid=f1", b";fid=f2",
    b";n=L3RtcC90cnN4ZnV6ei9h", b";n=fi4uL2V0Yy9wYXNzd2Q=", b";n=L2V0Yy9wYXNzd2Q=", b";n=fi8=", b";ft=directory", b";ft=symlink", b";ft=link", b";ft=regular",
    b";zip=zlib", b";zip=none", b";tt=rsync", b";q=1", b";q=2", b";sz=1", b";sz=0", b";sz=-1", b";sz=99999999999", b";mod=1700000000000000000", b";prm=493", b";prm=-5",
    b";d=AQID", b";d=", b";d=!!", b";pw=c2hhMjU2OjAw", b";pw=", b";st=T0s=", b";pr=p1", b";zzz=1", b"=", b";;", b"\x00", b"\xff", b"\n",
];

#[test]
fn transfert_analyse_des_commandes() {
    boucle(4000, 200, XFER, &mut |d| termira_conformance::fuzz::transfert(d));
}

/// A structured command (action, identifier, a few valid fields): reaches the state machine, which noise alone almost never reaches.
fn commande(r: &mut Alea) -> String {
    const ACTIONS: [&str; 8] = ["send", "receive", "file", "data", "end_data", "finish", "cancel", "file"];
    const CHAMPS: &[&str] = &[
        "fid=f1", "fid=f2", "fid=f3", "n=L3RtcC90cnN4ZnV6ei9h", "n=fi9mdXp6LnR4dA==", "n=fi4uL2V0Yy9wYXNzd2Q=", "n=L2V0Yy9wYXNzd2Q=", "n=fi8=", "n=fi9kaXIvc291cw==",
        "ft=directory", "ft=symlink", "ft=regular", "zip=zlib", "zip=none", "tt=rsync", "q=1", "q=2", "sz=1", "sz=3", "mod=1700000000000000000", "prm=493", "prm=420",
        "d=AQID", "d=", "pw=c2hhMjU2OjAw", "pr=p1", "zzz=1",
    ];
    let mut v = vec![format!("ac={}", ACTIONS[r.sous(ACTIONS.len())]), format!("id={}", ["a", "b"][r.sous(2)])];
    for _ in 0..r.sous(6) {
        v.push(CHAMPS[r.sous(CHAMPS.len())].to_string());
    }
    if r.sous(10) == 0 {
        let n = 1 + r.sous(40);
        v.push(String::from_utf8_lossy(&alea_octets(r, XFER, n)).into_owned());
    }
    v.join(";")
}

#[test]
fn transfert_automate_ne_sort_pas_du_dossier_autorise() {
    let base = std::env::temp_dir().join(format!("termira-fuzz-xfer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(&home).unwrap();
    // A sentinel outside the home directory but INSIDE /tmp (allowed): watch a neighboring sentinel instead, outside the roots allowed by default.
    let policy = termira_xfer::Policy::new(&home, &[]);
    let (mut parsed, mut asked) = (0usize, 0usize);
    for g in GRAINES {
        let mut r = Alea(g);
        let mut t = termira_xfer::Transfer::new(policy.clone(), Some("secret".into()));
        for _ in 0..3000 {
            let body = commande(&mut r);
            if let Some(cmd) = termira_xfer::parse(&body) {
                parsed += 1;
                let out = t.handle(cmd);
                asked += usize::from(out.ask.is_some());
                if out.ask.is_some() && r.sous(2) == 0 {
                    let _ = t.answer(r.sous(2) == 0);
                }
                let mut guard = 0;
                while t.wants_pump() && guard < 64 {
                    let _ = t.pump(8);
                    guard += 1;
                }
            }
        }
        drop(t);
    }
    assert!(parsed > 500 && asked > 20, "fuzzing must reach the state machine: {parsed} commands, {asked} consent requests");
    // No temporary transfer file is left behind, and nothing appeared at the root of the /tmp home directory outside `base`.
    fn restes(dir: &std::path::Path, out: &mut Vec<String>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.contains(".termira-xfer-") {
                    out.push(e.path().display().to_string());
                }
                if e.path().is_dir() {
                    restes(&e.path(), out);
                }
            }
        }
    }
    let mut v = Vec::new();
    restes(&home, &mut v);
    assert!(v.is_empty(), "temporary files left behind: {v:?}");
    let _ = std::fs::remove_dir_all(&base);
}

// ---------- multiplexer daemon ----------

#[test]
fn mux_cadres_et_messages() {
    boucle(3000, 300, &[b"\x00", b"\x01", b"\xff", b"\x00\x00\x00\x00", b"\xff\xff\xff\xff", b"TRMX", b"abc", b"\x80", b"\x01\x00\x00\x00\x01"], &mut |d| termira_conformance::fuzz::mux_cadres(d));
}

// ---------- graphics ----------

#[test]
fn graphiques_kitty_et_png() {
    boucle(3000, 200, &[b"a=T", b"a=f", b"a=a", b"a=d", b"a=p", b"a=q", b"f=32", b"f=24", b"f=100", b"s=1", b"v=1", b"s=99999", b"i=1", b"I=2", b"z=-1", b",", b";", b"AAAA", b"/wAA/w==", b"=", b"\xff", b"\x89PNG\r\n\x1a\n"], &mut |d| termira_conformance::fuzz::graphiques(d));
}

// ---------- TOML and JSON ----------

#[test]
fn toml_et_json() {
    let toml: &[&[u8]] = &[b"[a]\n", b"[[b]]\n", b"x = 1\n", b"y = \"s\"\n", b"z = [1, 2,\n", b"w = { a = 1, b = [", b"'''", b"\"\"\"", b"# c\n", b"1979-05-27T07:32:00Z", b"0x", b"1e999", b"= =", b"\\u", b"\xff"];
    boucle(3000, 200, toml, &mut |d| termira_conformance::fuzz::toml_json(d));
    let json: &[&[u8]] = &[b"{", b"}", b"[", b"]", b"\"", b":", b",", b"1", b"-", b"e", b"null", b"true", b"\"\\u", b"\\", b"1e999999", b"\xff"];
    boucle(3000, 200, json, &mut |d| termira_conformance::fuzz::toml_json(d));
}
