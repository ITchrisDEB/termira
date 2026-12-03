//! TLS transport for the daemon and the remote domains (`rustls` with the pure-Rust RustCrypto provider, TLS 1.3 only).
//!
//! * Identities are self-signed ECDSA P-256 certificates generated here (a small DER writer, no `rcgen`),
//!   stored as DER next to the daemon state (`tls/<name>.crt`, `tls/<name>.key`, key mode 0600).
//! * Nobody is trusted through a certificate authority: peers are identified by the SHA-256 fingerprint of their
//!   certificate. The client pins the server's fingerprint ([`Trust::Pin`]) or remembers it on first use like SSH's
//!   `known_hosts` ([`Trust::KnownHosts`]); a changed fingerprint is always refused. The expiry of the pinned
//!   certificate is still enforced.
//! * Optional client certificates: when the daemon is given a list of client fingerprints, a client certificate is
//!   mandatory and a client that presents one of them is the owner (the proxy supplies the token, as for SSH).
//!   Without the list, every client is treated as a guest and must present a token in `Hello`.
//! * The TLS stream is relayed to the existing protocol through a socket pair: the daemon side reuses
//!   [`run_proxy_as`](crate::proxy::run_proxy_as), the client side hands the other end to [`Client`](crate::Client).

use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{ClientConfig, ClientConnection, Connection, DigitallySignedStruct, DistinguishedName, Error as TlsError, ServerConfig, ServerConnection, SignatureScheme};

use crate::domain::Connection as MuxConnection;

/// Handshake and connect deadline.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Simultaneous TLS connections accepted by the daemon (handshake included).
pub const MAX_CONNECTIONS: usize = 64;

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls_rustcrypto::provider())
}

/// The few primitives used outside rustls (fingerprints, identity generation), from RustCrypto.
mod prim {
    use p256::ecdsa::signature::Signer;
    use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey};
    use sha2::{Digest, Sha256};

    pub fn sha256(data: &[u8]) -> [u8; 32] {
        Sha256::digest(data).into()
    }

    pub fn random(buf: &mut [u8]) -> Result<(), ()> {
        use getrandom::rand_core::TryRng;
        getrandom::SysRng.try_fill_bytes(buf).map_err(|_| ())
    }

    /// New P-256 key: (PKCS#8 DER, uncompressed public point).
    pub fn generate_p256() -> Result<(Vec<u8>, Vec<u8>), ()> {
        loop {
            let mut raw = [0u8; 32];
            random(&mut raw)?;
            // Rejects zero and values >= the group order (probability ~2^-32); draw again.
            if let Ok(sk) = p256::ecdsa::SigningKey::from_slice(&raw) {
                let pkcs8 = sk.to_pkcs8_der().map_err(|_| ())?.as_bytes().to_vec();
                return Ok((pkcs8, sk.verifying_key().to_sec1_point(false).as_bytes().to_vec()));
            }
        }
    }

    /// ECDSA P-256 / SHA-256 signature, ASN.1 DER (deterministic, RFC 6979).
    pub fn sign_p256(pkcs8: &[u8], msg: &[u8]) -> Result<Vec<u8>, ()> {
        let sk = p256::ecdsa::SigningKey::from_pkcs8_der(pkcs8).map_err(|_| ())?;
        let sig: p256::ecdsa::Signature = sk.try_sign(msg).map_err(|_| ())?;
        Ok(sig.to_der().as_bytes().to_vec())
    }
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn tls_err(e: TlsError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("TLS: {e}"))
}

// ---------------------------------------------------------------------------------------------
// Fingerprints
// ---------------------------------------------------------------------------------------------

/// `SHA256:aa:bb:...` fingerprint of a DER certificate.
pub fn fingerprint(der: &[u8]) -> String {
    let d = prim::sha256(der);
    let hex: Vec<String> = d.iter().map(|b| format!("{b:02x}")).collect();
    format!("SHA256:{}", hex.join(":"))
}

/// Normalizes a user-supplied fingerprint (optional `SHA256:` prefix, optional colons, any case) to 64 hex digits.
pub fn parse_fingerprint(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s.strip_prefix("SHA256:").or_else(|| s.strip_prefix("sha256:")).unwrap_or(s);
    let hex: String = s.chars().filter(|c| *c != ':').collect::<String>().to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

fn fp_hex(der: &[u8]) -> String {
    parse_fingerprint(&fingerprint(der)).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Minimal DER writer and reader
// ---------------------------------------------------------------------------------------------

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    let n = content.len();
    if n < 0x80 {
        v.push(n as u8);
    } else if n < 0x100 {
        v.extend([0x81, n as u8]);
    } else {
        v.extend([0x82, (n >> 8) as u8, n as u8]);
    }
    v.extend_from_slice(content);
    v
}

fn read_tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = b.split_first()?;
    let (&l0, rest) = rest.split_first()?;
    let (len, rest) = if l0 < 0x80 {
        (l0 as usize, rest)
    } else {
        let k = (l0 & 0x7f) as usize;
        if k == 0 || k > 3 || rest.len() < k {
            return None;
        }
        (rest[..k].iter().fold(0usize, |a, x| (a << 8) | *x as usize), &rest[k..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

const OID_ECDSA_SHA256: [u8; 8] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const OID_EC_PUBLIC_KEY: [u8; 7] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_P256: [u8; 8] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const OID_COMMON_NAME: [u8; 3] = [0x55, 0x04, 0x03];

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn der_time(secs: u64) -> Vec<u8> {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let (y, mo, d) = civil(days);
    let (h, mi, s) = (rem / 3600, rem % 3600 / 60, rem % 60);
    if (1950..2050).contains(&y) {
        tlv(0x17, format!("{:02}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z", y % 100).as_bytes())
    } else {
        tlv(0x18, format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z").as_bytes())
    }
}

fn parse_time(tag: u8, b: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(b).ok()?.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 if s.len() == 12 => {
            let yy: i64 = s[..2].parse().ok()?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, &s[2..])
        }
        0x18 if s.len() == 14 => (s[..4].parse().ok()?, &s[4..]),
        _ => return None,
    };
    let f = |i: usize| rest.get(i..i + 2)?.parse::<u32>().ok();
    let (mo, d, h, mi, sec) = (f(0)?, f(2)?, f(4)?, f(6)?, f(8)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let days = days_from_civil(year, mo, d);
    u64::try_from(days * 86_400 + (h * 3600 + mi * 60 + sec) as i64).ok()
}

/// `(notBefore, notAfter)` in seconds since the epoch, read from a DER X.509 certificate.
pub fn validity(der: &[u8]) -> Option<(u64, u64)> {
    let (_, cert, _) = read_tlv(der)?;
    let (_, tbs, _) = read_tlv(cert)?;
    let mut rest = tbs;
    let (t, _, r) = read_tlv(rest)?;
    rest = if t == 0xa0 { r } else { rest };
    // serial, signature algorithm, issuer
    for _ in 0..3 {
        rest = read_tlv(rest)?.2;
    }
    let (t, val, _) = read_tlv(rest)?;
    if t != 0x30 {
        return None;
    }
    let (t1, b1, r1) = read_tlv(val)?;
    let (t2, b2, _) = read_tlv(r1)?;
    Some((parse_time(t1, b1)?, parse_time(t2, b2)?))
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Refuses a certificate whose validity period does not contain `now`.
fn check_validity(der: &[u8], now: u64) -> Result<(), TlsError> {
    match validity(der) {
        Some((nb, na)) if nb <= now && now <= na => Ok(()),
        Some((nb, _)) if now < nb => Err(TlsError::InvalidCertificate(rustls::CertificateError::NotValidYet)),
        Some(_) => Err(TlsError::InvalidCertificate(rustls::CertificateError::Expired)),
        None => Err(TlsError::InvalidCertificate(rustls::CertificateError::BadEncoding)),
    }
}

// ---------------------------------------------------------------------------------------------
// Identities
// ---------------------------------------------------------------------------------------------

/// A certificate (DER) and its PKCS#8 private key.
#[derive(Clone)]
pub struct Identity {
    pub cert: Vec<u8>,
    key: Vec<u8>,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({})", self.fingerprint())
    }
}

/// Default lifetime of a generated certificate.
pub const DEFAULT_LIFETIME: Duration = Duration::from_secs(5 * 365 * 86_400);

impl Identity {
    /// Self-signed certificate valid between `not_before` and `not_after` (seconds since the epoch).
    pub fn generate(common_name: &str, not_before: u64, not_after: u64) -> io::Result<Identity> {
        let (pkcs8, public) = prim::generate_p256().map_err(|_| io::Error::other("key generation failed"))?;
        let mut serial = [0u8; 16];
        prim::random(&mut serial).map_err(|_| io::Error::other("no randomness"))?;
        serial[0] &= 0x7f;
        serial[0] |= 0x01;
        let sigalg = tlv(0x30, &tlv(0x06, &OID_ECDSA_SHA256));
        let name = tlv(0x30, &tlv(0x31, &tlv(0x30, &[tlv(0x06, &OID_COMMON_NAME), tlv(0x0c, common_name.as_bytes())].concat())));
        let spki = tlv(
            0x30,
            &[
                tlv(0x30, &[tlv(0x06, &OID_EC_PUBLIC_KEY), tlv(0x06, &OID_P256)].concat()),
                tlv(0x03, &[&[0u8][..], &public].concat()),
            ]
            .concat(),
        );
        let tbs = tlv(
            0x30,
            &[
                tlv(0xa0, &tlv(0x02, &[2])),
                tlv(0x02, &serial),
                sigalg.clone(),
                name.clone(),
                tlv(0x30, &[der_time(not_before), der_time(not_after)].concat()),
                name,
                spki,
            ]
            .concat(),
        );
        let sig = prim::sign_p256(&pkcs8, &tbs).map_err(|_| io::Error::other("signature failed"))?;
        let cert = tlv(0x30, &[tbs, sigalg, tlv(0x03, &[&[0u8][..], &sig].concat())].concat());
        Ok(Identity { cert, key: pkcs8 })
    }

    /// Valid from one hour ago (clock skew) for [`DEFAULT_LIFETIME`].
    pub fn generate_default(common_name: &str) -> io::Result<Identity> {
        let now = now_secs();
        Identity::generate(common_name, now.saturating_sub(3600), now + DEFAULT_LIFETIME.as_secs())
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.cert)
    }

    /// Reads `dir/<name>.crt` and `dir/<name>.key`.
    pub fn load(dir: &Path, name: &str) -> io::Result<Identity> {
        let cert = fs::read(dir.join(format!("{name}.crt")))?;
        let key = fs::read(dir.join(format!("{name}.key")))?;
        if validity(&cert).is_none() {
            return Err(bad(format!("{name}.crt is not a DER certificate")));
        }
        Ok(Identity { cert, key })
    }

    pub fn save(&self, dir: &Path, name: &str) -> io::Result<()> {
        crate::paths::ensure_private_dir(dir)?;
        for (file, data, mode) in [(format!("{name}.key"), &self.key, 0o600), (format!("{name}.crt"), &self.cert, 0o644)] {
            let tmp = dir.join(format!("{file}.tmp"));
            let _ = fs::remove_file(&tmp);
            let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
            f.write_all(data)?;
            drop(f);
            fs::rename(&tmp, dir.join(&file))?;
        }
        Ok(())
    }

    /// Loads the identity, or generates and stores it on first use. The flag is true when it was just created.
    pub fn load_or_create(dir: &Path, name: &str, common_name: &str) -> io::Result<(Identity, bool)> {
        match Identity::load(dir, name) {
            Ok(id) => Ok((id, false)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let id = Identity::generate_default(common_name)?;
                id.save(dir, name)?;
                Ok((id, true))
            }
            Err(e) => Err(e),
        }
    }

    fn chain(&self) -> Vec<CertificateDer<'static>> {
        vec![CertificateDer::from(self.cert.clone())]
    }

    fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.clone()))
    }
}

/// Where the TLS files of a daemon instance live.
pub fn tls_dir(paths: &crate::Paths) -> PathBuf {
    paths.state.join("tls")
}

/// The revocation list of a TLS directory: one client fingerprint per line (`SHA256:aa:bb:... # reason`).
pub fn revoked_path(dir: &Path) -> PathBuf {
    dir.join("revoked")
}

/// Fingerprints (lower-case hex, no prefix) of the revocation list; a missing file is an empty list.
pub fn load_revoked(file: &Path) -> io::Result<Vec<String>> {
    match fs::read_to_string(file) {
        Ok(t) => Ok(t.lines().filter_map(|l| parse_fingerprint(l.split('#').next().unwrap_or("").trim())).collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

/// Adds `fingerprint` to the revocation list. False if it was already there. The daemon reads the file at every
/// handshake, so the revocation takes effect for the next connection without a restart (a connection already open is not cut).
pub fn revoke(file: &Path, fingerprint: &str, reason: &str) -> io::Result<bool> {
    let fp = parse_fingerprint(fingerprint).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid fingerprint"))?;
    if load_revoked(file)?.contains(&fp) {
        return Ok(false);
    }
    if let Some(dir) = file.parent() {
        crate::paths::ensure_private_dir(dir)?;
    }
    let mut f = fs::OpenOptions::new().create(true).append(true).mode(0o600).open(file)?;
    let reason: String = reason.chars().filter(|c| !c.is_control()).collect();
    let shown = format!("SHA256:{}", fp.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(":"));
    if reason.is_empty() {
        writeln!(f, "{shown}")?;
    } else {
        writeln!(f, "{shown} # {reason}")?;
    }
    Ok(true)
}

/// Replaces the identity `name` of `dir` with a new key and certificate. Returns the old fingerprint (if there was one)
/// and the new one. A running daemon uses the new server certificate from its next connection; clients that pinned the
/// old one must pin the new one; a rotated client certificate must be listed again by the daemon (`--allow-client`).
pub fn rotate(dir: &Path, name: &str, common_name: &str) -> io::Result<(Option<String>, String)> {
    let old = Identity::load(dir, name).ok().map(|i| i.fingerprint());
    let id = Identity::generate_default(common_name)?;
    id.save(dir, name)?;
    Ok((old, id.fingerprint()))
}

// ---------------------------------------------------------------------------------------------
// Verifiers
// ---------------------------------------------------------------------------------------------

/// How a client decides to trust a server certificate.
#[derive(Debug, Clone)]
pub enum Trust {
    /// The server certificate must have exactly this fingerprint.
    Pin(String),
    /// `known_hosts`-style file: lines `ADDR SHA256:...`. An address already listed must match; an unknown one is refused
    /// unless `accept_new`, in which case its fingerprint is recorded once the handshake has succeeded.
    KnownHosts { file: PathBuf, accept_new: bool },
}

fn known_lookup(file: &Path, addr: &str) -> io::Result<Option<String>> {
    let text = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(text.lines().filter_map(|l| l.split_once(' ')).find(|(a, _)| *a == addr).and_then(|(_, fp)| parse_fingerprint(fp)))
}

fn known_record(file: &Path, addr: &str, fp: &str) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut f = fs::OpenOptions::new().create(true).append(true).mode(0o600).open(file)?;
    writeln!(f, "{addr} sha256:{fp}")
}

#[derive(Debug)]
struct PinVerifier {
    expected: Option<String>,
    algs: WebPkiSupportedAlgorithms,
    /// Fingerprint seen when the address was unknown and `accept_new` allows recording it.
    learned: Mutex<Option<String>>,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, _inter: &[CertificateDer<'_>], _name: &ServerName<'_>, _ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, TlsError> {
        let fp = fp_hex(end_entity);
        check_validity(end_entity, now.as_secs())?;
        match &self.expected {
            Some(e) if *e == fp => Ok(ServerCertVerified::assertion()),
            Some(_) => Err(TlsError::General("server certificate fingerprint does not match the pinned one".into())),
            None => {
                *self.learned.lock().unwrap() = Some(fp);
                Ok(ServerCertVerified::assertion())
            }
        }
    }

    fn verify_tls12_signature(&self, m: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls12_signature(m, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(&self, m: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(m, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

#[derive(Debug)]
struct AllowClients {
    /// Fingerprints that may connect (owners). Empty: any certificate is accepted, none is required (guest identities).
    allowed: Vec<String>,
    /// Revocation list, read at every handshake.
    revoked: Option<PathBuf>,
    algs: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for AllowClients {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    /// With a list of owners a certificate is mandatory; without one it is only an identity that a guest may show.
    fn client_auth_mandatory(&self) -> bool {
        !self.allowed.is_empty()
    }

    fn verify_client_cert(&self, end_entity: &CertificateDer<'_>, _inter: &[CertificateDer<'_>], now: UnixTime) -> Result<ClientCertVerified, TlsError> {
        check_validity(end_entity, now.as_secs())?;
        let fp = fp_hex(end_entity);
        if let Some(file) = &self.revoked {
            // An unreadable list refuses everybody: failing open would defeat a revocation.
            match load_revoked(file) {
                Ok(l) if l.contains(&fp) => return Err(TlsError::General("client certificate was revoked".into())),
                Ok(_) => {}
                Err(_) => return Err(TlsError::General("revocation list unreadable".into())),
            }
        }
        // The handshake proves that the peer owns the key of this certificate (`verify_tls13_signature`); with no list the
        // certificate is only the identity of a guest, who still needs an invite and the host's consent.
        if self.allowed.is_empty() || self.allowed.contains(&fp) {
            Ok(ClientCertVerified::assertion())
        } else {
            Err(TlsError::General("client certificate is not authorized".into()))
        }
    }

    fn verify_tls12_signature(&self, m: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls12_signature(m, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(&self, m: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(m, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

// ---------------------------------------------------------------------------------------------
// Pump: a rustls connection <-> a local socket
// ---------------------------------------------------------------------------------------------

fn flush_tls(conn: &mut Connection, tcp: &mut TcpStream) -> io::Result<()> {
    while conn.wants_write() {
        match conn.write_tls(tcp) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Relays plaintext between `conn` (over `tcp`) and `local` until either side ends or fails.
fn pump(mut conn: Connection, mut tcp: TcpStream, mut local: UnixStream, mut watch: Option<RevokeWatch>) {
    let _ = pump_inner(&mut conn, &mut tcp, &mut local, &mut watch);
    let _ = local.shutdown(std::net::Shutdown::Both);
    let _ = tcp.shutdown(std::net::Shutdown::Both);
}

/// Moves the plaintext rustls has buffered to `local`. True when the peer closed the stream cleanly.
fn drain(conn: &mut Connection, local: &mut UnixStream, buf: &mut [u8]) -> io::Result<bool> {
    loop {
        match conn.reader().read(buf) {
            Ok(0) => return Ok(true),
            Ok(n) => local.write_all(&buf[..n])?,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) => return Err(e),
        }
    }
}

/// How often a live connection looks at the revocation list.
const REVOKE_POLL: Duration = Duration::from_millis(250);

/// Closes a live connection once its client certificate shows up in the revocation list.
struct RevokeWatch {
    file: PathBuf,
    fingerprint: String,
    stamp: Option<(std::time::SystemTime, u64)>,
    last: Instant,
}

impl RevokeWatch {
    fn new(file: PathBuf, fingerprint: String) -> RevokeWatch {
        // No stamp yet: the first check always reads the list (it may have changed since the handshake).
        RevokeWatch { file, fingerprint, stamp: None, last: Instant::now() - REVOKE_POLL }
    }

    /// True when the list changed and now contains this peer. An unreadable list keeps the connection (retried next time).
    fn revoked(&mut self) -> bool {
        if self.last.elapsed() < REVOKE_POLL {
            return false;
        }
        self.last = Instant::now();
        let Ok(m) = std::fs::metadata(&self.file) else { return false };
        let stamp = (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len());
        if self.stamp == Some(stamp) {
            return false;
        }
        match load_revoked(&self.file) {
            Ok(list) => {
                self.stamp = Some(stamp);
                list.contains(&self.fingerprint)
            }
            Err(_) => false,
        }
    }
}

fn pump_inner(conn: &mut Connection, tcp: &mut TcpStream, local: &mut UnixStream, watch: &mut Option<RevokeWatch>) -> io::Result<()> {
    tcp.set_read_timeout(None)?;
    tcp.set_write_timeout(None)?;
    tcp.set_nonblocking(true)?;
    let mut buf = vec![0u8; 1 << 15];
    loop {
        // Plaintext may already sit in rustls: the handshake loop reads whatever followed the peer's Finished
        // (typically the first protocol frame), and no further socket event would ever announce it.
        if drain(conn, local, &mut buf)? {
            return Ok(());
        }
        if let Some(w) = watch.as_mut() {
            if w.revoked() {
                eprintln!("termira-mux: TLS client {} revoked: connection closed", w.fingerprint);
                conn.send_close_notify();
                let _ = flush_tls(conn, tcp);
                return Ok(());
            }
        }
        flush_tls(conn, tcp)?;
        let backlog = conn.wants_write();
        let mut fds = [
            libc::pollfd { fd: tcp.as_raw_fd(), events: libc::POLLIN | if backlog { libc::POLLOUT } else { 0 }, revents: 0 },
            libc::pollfd { fd: local.as_raw_fd(), events: if backlog { 0 } else { libc::POLLIN }, revents: 0 },
        ];
        // SAFETY: `fds` is a valid array of two pollfd structures for the duration of the call.
        let r = unsafe { libc::poll(fds.as_mut_ptr(), 2, 250) };
        if r < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            match conn.read_tls(tcp) {
                Ok(0) => return Ok(()),
                Ok(_) => {
                    if let Err(e) = conn.process_new_packets() {
                        let _ = flush_tls(conn, tcp);
                        return Err(tls_err(e));
                    }
                    if drain(conn, local, &mut buf)? {
                        return Ok(());
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if fds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            match local.read(&mut buf) {
                Ok(0) => {
                    conn.send_close_notify();
                    let _ = flush_tls(conn, tcp);
                    return Ok(());
                }
                Ok(n) => conn.writer().write_all(&buf[..n])?,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Finishes the handshake in blocking mode within `HANDSHAKE_TIMEOUT`.
fn handshake(conn: &mut Connection, tcp: &mut TcpStream) -> io::Result<()> {
    tcp.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    tcp.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let start = Instant::now();
    while conn.is_handshaking() {
        if start.elapsed() > HANDSHAKE_TIMEOUT {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "TLS handshake timed out"));
        }
        match conn.complete_io(tcp) {
            Ok((0, 0)) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "TLS handshake: connection closed")),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Err(io::Error::new(io::ErrorKind::TimedOut, "TLS handshake timed out")),
            Err(e) => return Err(e),
        }
    }
    flush_tls_blocking(conn, tcp)
}

fn flush_tls_blocking(conn: &mut Connection, tcp: &mut TcpStream) -> io::Result<()> {
    while conn.wants_write() {
        conn.write_tls(tcp)?;
    }
    Ok(())
}

fn keepalive(tcp: &TcpStream) {
    let _ = tcp.set_nodelay(true);
    let on: libc::c_int = 1;
    // SAFETY: setsockopt reads `size_of::<c_int>()` bytes from a valid c_int for a socket owned by `tcp`.
    unsafe {
        libc::setsockopt(tcp.as_raw_fd(), libc::SOL_SOCKET, libc::SO_KEEPALIVE, &on as *const _ as *const libc::c_void, std::mem::size_of::<libc::c_int>() as libc::socklen_t);
    }
}

// ---------------------------------------------------------------------------------------------
// Server side
// ---------------------------------------------------------------------------------------------

/// TLS listener settings of the daemon.
#[derive(Debug, Clone)]
pub struct TlsListen {
    /// `host:port` to bind (port 0: any).
    pub addr: String,
    /// Directory of `server.crt`/`server.key` (generated on first run); default [`tls_dir`].
    pub dir: Option<PathBuf>,
    /// Fingerprints of client certificates that are the owner. Non-empty: a client certificate is mandatory.
    pub allowed_clients: Vec<String>,
}

impl TlsListen {
    pub fn new(addr: &str) -> TlsListen {
        TlsListen { addr: addr.to_string(), dir: None, allowed_clients: vec![] }
    }
}

pub(crate) fn server_config(id: &Identity, allowed: &[String], revoked: Option<PathBuf>) -> io::Result<Arc<ServerConfig>> {
    let p = provider();
    let b = ServerConfig::builder_with_provider(p.clone()).with_protocol_versions(&[&rustls::version::TLS13]).map_err(tls_err)?;
    let b = b.with_client_cert_verifier(Arc::new(AllowClients { allowed: allowed.to_vec(), revoked, algs: p.signature_verification_algorithms }));
    Ok(Arc::new(b.with_single_cert(id.chain(), id.private_key()).map_err(tls_err)?))
}

/// Serves one accepted TCP connection: handshake, then the protocol is relayed to the daemon's socket by the regular proxy.
pub(crate) fn serve_tcp(cfg: Arc<ServerConfig>, mut tcp: TcpStream, paths: crate::Paths, owner_by_cert: bool, revoked: Option<PathBuf>) {
    keepalive(&tcp);
    let Ok(sc) = ServerConnection::new(cfg) else { return };
    let mut conn = Connection::from(sc);
    if handshake(&mut conn, &mut tcp).is_err() {
        return;
    }
    // A mandatory client certificate that passed the verifier makes this peer the owner.
    let watch = revoked.zip(conn.peer_certificates().and_then(|c| c.first()).and_then(|c| parse_fingerprint(&fingerprint(c.as_ref())))).map(|(f, fp)| RevokeWatch::new(f, fp));
    let guest = !(owner_by_cert && conn.peer_certificates().is_some_and(|c| !c.is_empty()));
    // The verified certificate of a guest becomes its identity at the daemon (put in front of `Hello` by the proxy).
    let attest = guest.then(|| conn.peer_certificates().and_then(|c| c.first()).map(|c| fingerprint(c.as_ref()))).flatten();
    let Ok((near, far)) = UnixStream::pair() else { return };
    let (Ok(r), Ok(w)) = (far.try_clone(), far.try_clone()) else { return };
    let _ = std::thread::Builder::new().name("mux-tls-proxy".into()).spawn(move || {
        let _ = crate::proxy::run_proxy_peer(&paths, r, w, guest, attest.as_deref());
        let _ = far.shutdown(std::net::Shutdown::Both);
    });
    pump(conn, tcp, near, watch);
}

// ---------------------------------------------------------------------------------------------
// Client side
// ---------------------------------------------------------------------------------------------

/// A remote daemon reached over TLS.
#[derive(Debug, Clone)]
pub struct TlsDomain {
    /// `host:port`.
    pub addr: String,
    pub trust: Trust,
    /// Certificate presented to the server (optional; makes the client the owner when the daemon lists its fingerprint).
    pub client_identity: Option<Identity>,
    /// Owner token to present in `Hello` (empty: rely on the client certificate).
    pub token: String,
    pub connect_timeout: Duration,
}

impl TlsDomain {
    pub fn new(addr: &str, trust: Trust) -> TlsDomain {
        TlsDomain { addr: addr.to_string(), trust, client_identity: None, token: String::new(), connect_timeout: HANDSHAKE_TIMEOUT }
    }

    pub(crate) fn connect(&self, owner: bool) -> io::Result<MuxConnection> {
        let p = provider();
        let (expected, record) = match &self.trust {
            Trust::Pin(fp) => (Some(parse_fingerprint(fp).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid fingerprint"))?), None),
            Trust::KnownHosts { file, accept_new } => match known_lookup(file, &self.addr)? {
                Some(fp) => (Some(fp), None),
                None if *accept_new => (None, Some(file.clone())),
                None => return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not in {}: connect once with --accept-new after checking its fingerprint", self.addr, file.display()))),
            },
        };
        let verifier = Arc::new(PinVerifier { expected, algs: p.signature_verification_algorithms, learned: Mutex::new(None) });
        let b = ClientConfig::builder_with_provider(p).with_protocol_versions(&[&rustls::version::TLS13]).map_err(tls_err)?.dangerous().with_custom_certificate_verifier(verifier.clone());
        // The certificate is shown whenever there is one: an owner proves it is listed, a guest gives the host a key to recognise.
        let cfg = match &self.client_identity {
            Some(id) => b.with_client_auth_cert(id.chain(), id.private_key()).map_err(tls_err)?,
            None => b.with_no_client_auth(),
        };
        let deadline = Instant::now() + self.connect_timeout;
        let mut last = io::Error::new(io::ErrorKind::NotFound, "no address resolved");
        let mut tcp = None;
        for a in self.addr.to_socket_addrs()? {
            let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(100));
            match TcpStream::connect_timeout(&a, left) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last = e,
            }
        }
        let mut tcp = tcp.ok_or(last)?;
        keepalive(&tcp);
        let name = ServerName::try_from("termira-mux").map_err(|_| io::Error::other("server name"))?;
        let mut conn = Connection::from(ClientConnection::new(Arc::new(cfg), name).map_err(tls_err)?);
        handshake(&mut conn, &mut tcp)?;
        if let (Some(file), Some(fp)) = (record, verifier.learned.lock().unwrap().take()) {
            known_record(&file, &self.addr, &fp)?;
        }
        let (near, far) = UnixStream::pair()?;
        let (reader, writer, closer_end) = (far.try_clone()?, far.try_clone()?, far);
        std::thread::Builder::new().name("mux-tls-pump".into()).spawn(move || pump(conn, tcp, near, None))?;
        let closer: Box<dyn Fn() + Send + Sync> = Box::new(move || {
            let _ = closer_end.shutdown(std::net::Shutdown::Both);
        });
        Ok(MuxConnection { reader: Box::new(reader), writer: Box::new(writer), child: None, token: if owner { self.token.clone() } else { String::new() }, closer: Some(closer) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_aller_retour() {
        for secs in [0u64, 86_399, 951_782_400, 1_785_000_000, 2_524_608_000, 4_102_444_800] {
            let t = der_time(secs);
            assert_eq!(parse_time(t[0], &t[2..]), Some(secs), "{secs}");
        }
    }

    #[test]
    fn certificat_valide_et_empreinte() {
        let id = Identity::generate("t", 1_000_000, 2_000_000_000).unwrap();
        assert_eq!(validity(&id.cert), Some((1_000_000, 2_000_000_000)));
        let fp = id.fingerprint();
        assert!(fp.starts_with("SHA256:") && fp.len() == 7 + 95);
        assert_eq!(parse_fingerprint(&fp), parse_fingerprint(&fp.to_lowercase().replace("sha256:", "")));
        assert!(parse_fingerprint("abc").is_none());
        assert!(check_validity(&id.cert, 1_500_000_000).is_ok());
        assert!(check_validity(&id.cert, 2_100_000_000).is_err());
        assert!(check_validity(&id.cert, 10).is_err());
    }

    #[test]
    fn liste_de_revocation() {
        let d = std::env::temp_dir().join(format!("trtls-rev-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let f = revoked_path(&d);
        assert!(load_revoked(&f).unwrap().is_empty());
        let id = Identity::generate_default("x").unwrap();
        assert!(revoke(&f, &id.fingerprint(), "lost\nlaptop").unwrap());
        assert!(!revoke(&f, &id.fingerprint(), "").unwrap());
        assert_eq!(load_revoked(&f).unwrap(), vec![parse_fingerprint(&id.fingerprint()).unwrap()]);
        assert!(revoke(&f, "not a fingerprint", "").is_err());
        assert_eq!(fs::read_to_string(&f).unwrap().lines().count(), 1);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rotation_remplace_l_identite() {
        let d = std::env::temp_dir().join(format!("trtls-rot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (none, first) = rotate(&d, "server", "t").unwrap();
        assert!(none.is_none());
        let (old, second) = rotate(&d, "server", "t").unwrap();
        assert_eq!(old, Some(first.clone()));
        assert_ne!(first, second);
        assert_eq!(Identity::load(&d, "server").unwrap().fingerprint(), second);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn known_hosts() {
        let d = std::env::temp_dir().join(format!("trtls-kh-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let f = d.join("known");
        assert_eq!(known_lookup(&f, "h:1").unwrap(), None);
        let fp = "ab".repeat(32);
        known_record(&f, "h:1", &fp).unwrap();
        assert_eq!(known_lookup(&f, "h:1").unwrap(), Some(fp));
        assert_eq!(known_lookup(&f, "h:2").unwrap(), None);
        let _ = fs::remove_dir_all(&d);
    }
}
