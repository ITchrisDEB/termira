//! ECDSA P-521 with SHA-512 signature verification.
//!
//! `rustls-rustcrypto` verifies P-256 and P-384 only, so a server certificate (or a certificate in its chain) signed
//! with a P-521 key was refused with "unsupported signature algorithm". This adds the missing verifier on top of the
//! RustCrypto `p521` crate (MIT or Apache-2.0) and the scheme `ecdsa_secp521r1_sha512` to the provider's list. Only
//! verification is added: the client never signs with P-521.

use std::sync::OnceLock;

use p521::ecdsa::signature::hazmat::PrehashVerifier;
use p521::ecdsa::{DerSignature, VerifyingKey};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{alg_id, AlgorithmIdentifier, InvalidSignature, SignatureVerificationAlgorithm};
use rustls::SignatureScheme;
use sha2::{Digest, Sha512};

#[derive(Debug)]
struct EcdsaP521Sha512;

impl SignatureVerificationAlgorithm for EcdsaP521Sha512 {
    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ECDSA_P521
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ECDSA_SHA512
    }

    fn verify_signature(&self, public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), InvalidSignature> {
        let signature = DerSignature::try_from(signature).map_err(|_| InvalidSignature)?;
        let key = VerifyingKey::from_sec1_bytes(public_key).map_err(|_| InvalidSignature)?;
        key.verify_prehash(&Sha512::digest(message), &signature).map_err(|_| InvalidSignature)
    }
}

static P521: &dyn SignatureVerificationAlgorithm = &EcdsaP521Sha512;

/// The algorithms of the base provider plus P-521.
fn algorithms(base: WebPkiSupportedAlgorithms) -> WebPkiSupportedAlgorithms {
    static CELL: OnceLock<WebPkiSupportedAlgorithms> = OnceLock::new();
    *CELL.get_or_init(|| {
        let all: &'static [&'static dyn SignatureVerificationAlgorithm] = Box::leak(base.all.iter().copied().chain([P521]).collect::<Vec<_>>().into_boxed_slice());
        static ONE: [&dyn SignatureVerificationAlgorithm; 1] = [P521];
        let one: &'static [&'static dyn SignatureVerificationAlgorithm] = &ONE;
        let mapping: &'static [(SignatureScheme, &'static [&'static dyn SignatureVerificationAlgorithm])] =
            Box::leak(base.mapping.iter().copied().chain([(SignatureScheme::ECDSA_NISTP521_SHA512, one)]).collect::<Vec<_>>().into_boxed_slice());
        WebPkiSupportedAlgorithms { all, mapping }
    })
}

/// `rustls-rustcrypto`'s provider with P-521 signature verification.
pub fn provider() -> CryptoProvider {
    let mut p = rustls_rustcrypto::provider();
    p.signature_verification_algorithms = algorithms(p.signature_verification_algorithms);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use p521::ecdsa::signature::Signer;
    use p521::ecdsa::SigningKey;

    fn pair(seed: u8) -> (SigningKey, Vec<u8>) {
        // A small scalar (the order of the curve is close to 2^521, so a repeated byte would be out of range).
        let mut scalar = [0u8; 66];
        scalar[65] = seed;
        scalar[64] = seed.wrapping_mul(7);
        let sk = SigningKey::from_slice(&scalar).unwrap();
        let pk = VerifyingKey::from(&sk).to_sec1_bytes().to_vec();
        (sk, pk)
    }

    #[test]
    fn a_p521_signature_verifies_and_a_tampered_one_does_not() {
        let (sk, pk) = pair(1);
        let sig: DerSignature = sk.sign(b"hello");
        assert!(P521.verify_signature(&pk, b"hello", sig.as_bytes()).is_ok());
        assert!(P521.verify_signature(&pk, b"hellp", sig.as_bytes()).is_err(), "other message");
        let (_, other) = pair(2);
        assert!(P521.verify_signature(&other, b"hello", sig.as_bytes()).is_err(), "other key");
        let mut bad = sig.as_bytes().to_vec();
        let n = bad.len() - 1;
        bad[n] ^= 1;
        assert!(P521.verify_signature(&pk, b"hello", &bad).is_err(), "damaged signature");
        assert!(P521.verify_signature(&pk, b"hello", b"not der").is_err());
        assert!(P521.verify_signature(b"not a key", b"hello", sig.as_bytes()).is_err());
    }

    #[test]
    fn the_provider_lists_the_p521_scheme_and_keeps_the_others() {
        let p = provider();
        let a = p.signature_verification_algorithms;
        assert!(a.supported_schemes().contains(&SignatureScheme::ECDSA_NISTP521_SHA512));
        for s in [SignatureScheme::ECDSA_NISTP256_SHA256, SignatureScheme::ECDSA_NISTP384_SHA384, SignatureScheme::ED25519, SignatureScheme::RSA_PSS_SHA256] {
            assert!(a.supported_schemes().contains(&s), "{s:?} lost");
        }
        assert_eq!(a.all.len(), rustls_rustcrypto::provider().signature_verification_algorithms.all.len() + 1);
    }
}
