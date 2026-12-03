//! HTTPS client against a local rustls server whose certificate comes from a throwaway CA generated here.
//! The CA is injected as an extra root; no internet, no system store involved in the success path.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::EncodePrivateKey;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use termira_assistant::{ask, ask_with_roots, Error, Provider, Settings};

fn tlv(tag: u8, c: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    match c.len() {
        n if n < 128 => v.push(n as u8),
        n if n < 256 => v.extend([0x81, n as u8]),
        n => v.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    v.extend_from_slice(c);
    v
}

fn name(cn: &str) -> Vec<u8> {
    tlv(0x30, &tlv(0x31, &tlv(0x30, &[tlv(0x06, &[0x55, 4, 3]), tlv(0x0c, cn.as_bytes())].concat())))
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    P256,
    P384,
    Ed25519,
    Rsa,
}

enum Sk {
    P256(SigningKey),
    P384(p384::ecdsa::SigningKey),
    Ed(ed25519_dalek::SigningKey),
    Rsa(Box<rsa::PrivateKey>),
}

struct Key {
    sk: Sk,
    pkcs8: Vec<u8>,
    spki: Vec<u8>,
}

fn random_32() -> [u8; 32] {
    use getrandom::rand_core::TryRng;
    let mut raw = [0u8; 32];
    getrandom::SysRng.try_fill_bytes(&mut raw).unwrap();
    raw
}

fn key_of(kind: Kind) -> Key {
    use p256::pkcs8::EncodePublicKey;
    match kind {
        Kind::P256 => loop {
            if let Ok(sk) = SigningKey::from_slice(&random_32()) {
                let (pkcs8, spki) = (sk.to_pkcs8_der().unwrap().as_bytes().to_vec(), sk.verifying_key().to_public_key_der().unwrap().as_bytes().to_vec());
                return Key { sk: Sk::P256(sk), pkcs8, spki };
            }
        },
        Kind::P384 => loop {
            let mut raw = [0u8; 48];
            raw[16..].copy_from_slice(&random_32());
            raw[..16].copy_from_slice(&random_32()[..16]);
            if let Ok(sk) = p384::ecdsa::SigningKey::from_slice(&raw) {
                let (pkcs8, spki) = (sk.to_pkcs8_der().unwrap().as_bytes().to_vec(), sk.verifying_key().to_public_key_der().unwrap().as_bytes().to_vec());
                return Key { sk: Sk::P384(sk), pkcs8, spki };
            }
        },
        Kind::Ed25519 => {
            let sk = ed25519_dalek::SigningKey::from_bytes(&random_32());
            let (pkcs8, spki) = (sk.to_pkcs8_der().unwrap().as_bytes().to_vec(), sk.verifying_key().to_public_key_der().unwrap().as_bytes().to_vec());
            Key { sk: Sk::Ed(sk), pkcs8, spki }
        }
        Kind::Rsa => {
            use rsa::pkcs8::EncodePrivateKey as _;
            let sk = rsa::PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
            let (pkcs8, spki) = (sk.to_pkcs8_der().unwrap().as_bytes().to_vec(), sk.to_public_key().to_public_key_der().unwrap().as_bytes().to_vec());
            Key { sk: Sk::Rsa(Box::new(sk)), pkcs8, spki }
        }
    }
}

#[allow(dead_code)]
fn key() -> Key {
    key_of(Kind::P256)
}

impl Key {
    /// (AlgorithmIdentifier DER, signature value) of `msg`.
    fn sign(&self, msg: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let ecdsa = |last: u8| tlv(0x30, &tlv(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, last]));
        match &self.sk {
            Sk::P256(k) => (ecdsa(2), Signer::<Signature>::sign(k, msg).to_der().as_bytes().to_vec()),
            Sk::P384(k) => (ecdsa(3), Signer::<p384::ecdsa::Signature>::sign(k, msg).to_der().as_bytes().to_vec()),
            Sk::Ed(k) => (tlv(0x30, &tlv(0x06, &[0x2b, 0x65, 0x70])), Signer::<ed25519_dalek::Signature>::sign(k, msg).to_bytes().to_vec()),
            Sk::Rsa(k) => {
                let sk = rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new((**k).clone());
                let sig: rsa::pkcs1v15::Signature = Signer::sign(&sk, msg);
                (tlv(0x30, &[tlv(0x06, &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 11]), vec![5, 0]].concat()), rsa::signature::SignatureEncoding::to_vec(&sig))
            }
        }
    }
}

/// Certificate for `subject` signed by `issuer`; `ca` adds basicConstraints CA:TRUE, `san` a DNS name.
fn cert(subject: &str, k: &Key, issuer: &str, ik: &Key, serial: u8, ca: bool, san: Option<&str>) -> Vec<u8> {
    let sigalg = ik.sign(b"").0;
    let mut exts = Vec::new();
    if ca {
        exts.push(tlv(0x30, &[tlv(0x06, &[0x55, 0x1d, 0x13]), tlv(0x01, &[0xff]), tlv(0x04, &tlv(0x30, &tlv(0x01, &[0xff])))].concat()));
    }
    if let Some(d) = san {
        exts.push(tlv(0x30, &[tlv(0x06, &[0x55, 0x1d, 0x11]), tlv(0x04, &tlv(0x30, &tlv(0x82, d.as_bytes())))].concat()));
    }
    let tbs = tlv(
        0x30,
        &[
            tlv(0xa0, &tlv(0x02, &[2])),
            tlv(0x02, &[serial]),
            sigalg.clone(),
            name(issuer),
            tlv(0x30, &[tlv(0x17, b"250101000000Z"), tlv(0x17, b"350101000000Z")].concat()),
            name(subject),
            k.spki.clone(),
            tlv(0xa3, &tlv(0x30, &exts.concat())),
        ]
        .concat(),
    );
    let sig = ik.sign(&tbs).1;
    tlv(0x30, &[tbs, sigalg, tlv(0x03, &[&[0u8][..], &sig].concat())].concat())
}

struct Pki {
    ca: Vec<u8>,
    leaf: Vec<u8>,
    leaf_key: Vec<u8>,
}

fn pki(san: &str) -> Pki {
    pki_with(san, Kind::P256, Kind::P256)
}

fn pki_with(san: &str, ca_kind: Kind, leaf_kind: Kind) -> Pki {
    let (ck, lk) = (key_of(ca_kind), key_of(leaf_kind));
    let ca = cert("termira test CA", &ck, "termira test CA", &ck, 1, true, None);
    let leaf = cert("server", &lk, "termira test CA", &ck, 2, false, Some(san));
    Pki { ca, leaf, leaf_key: lk.pkcs8 }
}

/// Provider of the test server: the same as the client's by default; the other one in the interop tests.
#[derive(Clone, Copy)]
enum Prov {
    #[cfg(feature = "interop-ring")]
    Ring,
    RustCrypto,
}

fn same_as_client() -> Prov {
    Prov::RustCrypto
}

fn provider_of(w: Prov) -> rustls::crypto::CryptoProvider {
    match w {
        #[cfg(feature = "interop-ring")]
        Prov::Ring => rustls::crypto::ring::default_provider(),
        Prov::RustCrypto => rustls_rustcrypto::provider(),
    }
}

fn server_config(p: &Pki, w: Prov) -> Arc<ServerConfig> {
    server_config_v(p, w, rustls::ALL_VERSIONS)
}

fn server_config_v(p: &Pki, w: Prov, versions: &[&'static rustls::SupportedProtocolVersion]) -> Arc<ServerConfig> {
    let provider = Arc::new(provider_of(w));
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(p.leaf.clone())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(p.leaf_key.clone())))
        .unwrap();
    Arc::new(cfg)
}

/// One TLS connection: reads the request, answers `reply`, closes cleanly. Returns the request text.
fn serve(p: &Pki, reply: Vec<u8>) -> (u16, mpsc::Receiver<String>) {
    serve_with(p, reply, same_as_client())
}

fn serve_with(p: &Pki, reply: Vec<u8>, w: Prov) -> (u16, mpsc::Receiver<String>) {
    serve_cfg(reply, server_config(p, w))
}

fn serve_cfg(reply: Vec<u8>, cfg: Arc<ServerConfig>) -> (u16, mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (sock, _) = l.accept().unwrap();
        let mut s = StreamOwned::new(ServerConnection::new(cfg).unwrap(), sock);
        let mut req = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = match s.read(&mut buf) {
                Ok(0) | Err(_) => return, // handshake refused by the client
                Ok(n) => n,
            };
            req.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&req).into_owned();
            if let Some(h) = text.find("\r\n\r\n") {
                let len = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                if req.len() >= h + 4 + len {
                    break;
                }
            }
        }
        tx.send(String::from_utf8_lossy(&req).into_owned()).unwrap();
        let _ = s.write_all(&reply);
        s.conn.send_close_notify();
        let _ = s.flush();
    });
    (port, rx)
}

fn ok(body: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
}

fn settings(host: &str, port: u16) -> Settings {
    Settings { provider: Provider::Ollama, endpoint: format!("https://{host}:{port}"), model: "m1".into(), api_key_env: String::new(), timeout: Duration::from_secs(5) }
}

#[test]
fn https_round_trip_with_private_ca_and_key() {
    let p = pki("localhost");
    let (port, rx) = serve(&p, ok(r#"{"message":{"content":"secure answer"}}"#));
    unsafe { std::env::set_var("TERMIRA_TEST_TLS_KEY", "tls-s3cret") };
    let mut s = settings("localhost", port);
    s.api_key_env = "TERMIRA_TEST_TLS_KEY".into();
    assert_eq!(ask_with_roots(&s, "q", "ctx", std::slice::from_ref(&p.ca)).unwrap(), "secure answer");
    let req = rx.recv().unwrap();
    assert!(req.starts_with("POST /api/chat HTTP/1.1\r\n"), "{req}");
    assert!(req.contains("Authorization: Bearer tls-s3cret\r\n"));
}

#[test]
fn unknown_ca_is_refused() {
    let p = pki("localhost");
    let (port, _rx) = serve(&p, ok("{}"));
    match ask(&settings("localhost", port), "q", "c") {
        Err(Error::Network(m)) => assert!(m.contains("TLS verification failed"), "{m}"),
        o => panic!("{o:?}"),
    }
}

#[test]
fn wrong_host_name_is_refused_even_with_the_ca_trusted() {
    let p = pki("localhost");
    let (port, _rx) = serve(&p, ok("{}"));
    // The certificate is valid for "localhost" only; connecting by IP must fail the name check.
    match ask_with_roots(&settings("127.0.0.1", port), "q", "c", std::slice::from_ref(&p.ca)) {
        Err(Error::Network(m)) => assert!(m.contains("TLS verification failed"), "{m}"),
        o => panic!("{o:?}"),
    }
    let p2 = pki("other.example");
    let (port, _rx) = serve(&p2, ok("{}"));
    assert!(matches!(ask_with_roots(&settings("localhost", port), "q", "c", std::slice::from_ref(&p2.ca)), Err(Error::Network(_))));
}

#[test]
fn reply_size_is_capped() {
    let p = pki("localhost");
    let big = "x".repeat(2 << 20);
    let (port, _rx) = serve(&p, ok(&big));
    assert!(matches!(ask_with_roots(&settings("localhost", port), "q", "c", std::slice::from_ref(&p.ca)), Err(Error::Protocol(m)) if m.contains("too large")));
}

#[test]
fn stalled_handshake_times_out() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let mut s = settings("localhost", port);
    s.timeout = Duration::from_millis(300);
    let t = std::time::Instant::now();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Network(_))));
    assert!(t.elapsed() < Duration::from_secs(3));
    drop(l);
}

#[test]
fn plain_http_still_refuses_a_key_to_a_remote_host() {
    let mut s = settings("example.org", 80);
    s.endpoint = "http://example.org".into();
    s.api_key_env = "HOME".into();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Config(_))));
    s.endpoint = "https://example.org".into();
    s.api_key_env = "TERMIRA_TEST_UNSET_VAR".into();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Config(m)) if m.contains("not set")), "https passes the key policy");
}

/// Interop against an independent implementation (`--features interop-ring`): the client is RustCrypto, the server is rustls + ring.
#[cfg(feature = "interop-ring")]
#[test]
fn interop_with_the_other_provider_as_server() {
    let other = Prov::Ring;
    let p = pki("localhost");
    let (port, rx) = serve_with(&p, ok(r#"{"message":{"content":"interop answer"}}"#), other);
    assert_eq!(ask_with_roots(&settings("localhost", port), "q", "ctx", std::slice::from_ref(&p.ca)).unwrap(), "interop answer");
    assert!(rx.recv().unwrap().starts_with("POST /api/chat HTTP/1.1\r\n"));
}

/// Every certificate key type a hosted API may use (ECDSA P-256 / P-384, Ed25519, RSA), in TLS 1.3 and TLS 1.2,
/// against a server built on each provider available in this build. Prints the matrix; fails on any miss.
#[test]
fn provider_matrix_key_types_and_versions() {
    let servers: Vec<(&str, Prov)> = vec![
        #[cfg(feature = "interop-ring")]
        ("ring", Prov::Ring),
        ("rustcrypto", Prov::RustCrypto),
    ];
    let versions: [(&str, &[&'static rustls::SupportedProtocolVersion]); 2] = [("TLS1.3", &[&rustls::version::TLS13]), ("TLS1.2", &[&rustls::version::TLS12])];
    let kinds = [(Kind::P256, Kind::P256), (Kind::P384, Kind::P384), (Kind::Ed25519, Kind::Ed25519), (Kind::Rsa, Kind::Rsa), (Kind::P256, Kind::Rsa), (Kind::Rsa, Kind::P256)];
    let mut failed = Vec::new();
    for (ca, leaf) in kinds {
        let p = pki_with("localhost", ca, leaf);
        for (sname, w) in &servers {
            for (vname, v) in versions {
                let (port, _rx) = serve_cfg(ok(r#"{"message":{"content":"m"}}"#), server_config_v(&p, *w, v));
                let r = ask_with_roots(&settings("localhost", port), "q", "c", std::slice::from_ref(&p.ca));
                let good = matches!(&r, Ok(a) if a == "m");
                eprintln!("server={sname} {vname} ca={ca:?} leaf={leaf:?}: {}", if good { "ok".to_string() } else { format!("FAIL {r:?}") });
                if !good {
                    failed.push(format!("server={sname} {vname} ca={ca:?} leaf={leaf:?}: {r:?}"));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
