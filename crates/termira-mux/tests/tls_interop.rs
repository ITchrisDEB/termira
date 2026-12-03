//! Interop of the mux TLS transport (pure-Rust RustCrypto provider) with an independent implementation:
//! rustls with the `ring` provider, in both directions. Needs `--features interop-ring`.
#![cfg(feature = "interop-ring")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring as ring_provider, verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, ServerConfig, ServerConnection, SignatureScheme, StreamOwned};
use termira_mux::share::ShareConfig;
use termira_mux::tls::{Identity, TlsDomain, TlsListen, Trust};
use termira_mux::{Client, Daemon, DaemonConfig, Paths};

static N: AtomicU32 = AtomicU32::new(0);

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("trtlsi-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The mux client (RustCrypto) against a ring server presenting a termira identity: the pinned handshake completes
/// (TLS 1.3, ECDSA P-256 CertificateVerify checked by the pure-Rust verifier) and the first protocol bytes arrive.
#[test]
fn mux_client_rustcrypto_to_ring_server() {
    let dir = tmp();
    let id = Identity::generate_default("interop").unwrap();
    id.save(&dir, "srv").unwrap();
    let key = std::fs::read(dir.join("srv.key")).unwrap();
    let cfg = ServerConfig::builder_with_provider(Arc::new(ring_provider::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(id.cert.clone())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key)))
        .unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let cfg = Arc::new(cfg);
    let server = std::thread::spawn(move || {
        let (sock, _) = l.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut s = StreamOwned::new(ServerConnection::new(cfg).unwrap(), sock);
        let mut b = [0u8; 256];
        let n = s.read(&mut b).unwrap_or(0);
        let suite = s.conn.negotiated_cipher_suite().map(|c| format!("{:?}", c.suite()));
        (n, suite)
    });
    let mut dom = TlsDomain::new(&addr, Trust::Pin(id.fingerprint()));
    dom.connect_timeout = Duration::from_secs(5);
    // The client sends `Hello`; the ring server never answers with the protocol, so the connect itself fails afterwards.
    let _ = Client::connect(&termira_mux::Domain::Tls(dom));
    let (n, suite) = server.join().unwrap();
    assert!(n > 0, "the ring server received no application data: handshake failed");
    assert!(suite.unwrap().starts_with("TLS13_"));
    // A wrong pin is refused by the pure-Rust client.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let cfg2 = ServerConfig::builder_with_provider(Arc::new(ring_provider::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(id.cert.clone())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(std::fs::read(dir.join("srv.key")).unwrap())))
        .unwrap();
    std::thread::spawn(move || {
        let (sock, _) = l.accept().unwrap();
        let mut s = StreamOwned::new(ServerConnection::new(Arc::new(cfg2)).unwrap(), sock);
        let _ = s.read(&mut [0u8; 16]);
    });
    let other = Identity::generate_default("x").unwrap().fingerprint();
    let mut dom = TlsDomain::new(&addr, Trust::Pin(other));
    dom.connect_timeout = Duration::from_secs(5);
    let e = Client::connect(&termira_mux::Domain::Tls(dom)).err().expect("must be refused").to_string();
    assert!(e.contains("fingerprint"), "{e}");
}

#[derive(Debug)]
struct AcceptAny(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// A ring client against the real daemon (RustCrypto server, certificate generated and signed by the pure-Rust code):
/// the ring side must accept the certificate's ECDSA signature and the CertificateVerify, in TLS 1.3.
#[test]
fn ring_client_to_mux_daemon_rustcrypto() {
    let base = tmp();
    let mut cfg = DaemonConfig::new(Paths::in_dir(&base));
    cfg.snapshot_interval = Duration::ZERO;
    cfg.share = ShareConfig { enabled: false, ..ShareConfig::default() };
    cfg.tls = Some(TlsListen::new("127.0.0.1:0"));
    let d = Daemon::start(cfg).unwrap();
    let (addr, fp) = d.tls_info().unwrap();
    let p = Arc::new(ring_provider::default_provider());
    let cc = ClientConfig::builder_with_provider(p.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAny(p)))
        .with_no_client_auth();
    let sock = std::net::TcpStream::connect(addr).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut s = StreamOwned::new(ClientConnection::new(Arc::new(cc), ServerName::try_from("termira-mux").unwrap()).unwrap(), sock);
    s.write_all(b"x").unwrap();
    s.flush().unwrap();
    assert!(!s.conn.is_handshaking());
    let seen = s.conn.peer_certificates().unwrap()[0].clone();
    assert_eq!(termira_mux::tls::fingerprint(&seen), fp);
    assert!(format!("{:?}", s.conn.negotiated_cipher_suite().unwrap().suite()).starts_with("TLS13_"));
}
