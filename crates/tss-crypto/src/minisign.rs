//! minisign 2 signatures, SLH-DSA-SHA2-128s only. Ed25519 is always refused.

use std::io::Cursor;

use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKey, SignatureBox};
use thiserror::Error;
use tss_wire::limits::{MAX_SIGNATURE, MINISIGN_KEY};
use zeroize::Zeroizing;

use crate::error::{CryptoError, Result};

/// Encoded public key: algorithm, key ID, key.
pub type PublicKeyBytes = [u8; MINISIGN_KEY];

pub(crate) struct AccountKey {
    secret: SecretKey,
    public: PublicKey,
}

impl AccountKey {
    pub(crate) fn generate() -> Result<Self> {
        let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::SlhDsa)
            .map_err(|_| CryptoError::Library("minisign key generation"))?;
        Ok(Self {
            secret: pair.sk,
            public: pair.pk,
        })
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let corrupt = |_| CryptoError::Corrupt("minisign secret key");
        let secret = SecretKey::from_bytes(bytes).map_err(corrupt)?;
        if secret.algorithm() != KeyAlgorithm::SlhDsa {
            return Err(CryptoError::Corrupt("minisign secret key"));
        }
        let public = PublicKey::from_secret_key(&secret).map_err(corrupt)?;
        Ok(Self { secret, public })
    }

    pub(crate) fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.secret.to_bytes())
    }

    pub(crate) fn public(&self) -> Result<PublicKeyBytes> {
        self.public
            .to_bytes()
            .try_into()
            .map_err(|_| CryptoError::Library("minisign public key"))
    }

    /// Signs `context || 0x00 || data`, with the context as trusted comment.
    pub(crate) fn sign(&self, context: &str, data: &[u8]) -> Result<String> {
        let message = Zeroizing::new(tss_wire::signing::message(context, data));
        minisign::sign(
            Some(&self.public),
            &self.secret,
            Cursor::new(&*message),
            Some(context),
            Some("signature from TSStoat"),
        )
        .map(SignatureBox::into_string)
        .map_err(|_| CryptoError::Library("minisign signature"))
    }
}

/// The text of a public key file, for the official `minisign` tool.
pub fn public_key_text(key: &PublicKeyBytes) -> Result<String> {
    PublicKey::from_bytes(key)
        .and_then(|key| key.to_box())
        .map(|text| text.to_string())
        .map_err(|_| CryptoError::Signature("minisign key"))
}

/// Verifies a signature made by [`AccountKey::sign`].
pub(crate) fn verify(
    key: &PublicKeyBytes,
    context: &'static str,
    data: &[u8],
    signature: &str,
) -> Result<()> {
    let refused = || CryptoError::Signature(context);
    let key = PublicKey::from_bytes(key).map_err(|_| refused())?;
    let message = Zeroizing::new(tss_wire::signing::message(context, data));
    let comment = verify_slh_dsa(&key, &message, signature).ok_or_else(refused)?;
    if comment != context {
        return Err(refused());
    }
    Ok(())
}

/// Returns the trusted comment if the signature is valid.
fn verify_slh_dsa(key: &PublicKey, message: &[u8], signature: &str) -> Option<String> {
    if signature.len() > MAX_SIGNATURE {
        return None;
    }
    let signature = SignatureBox::from_string(signature).ok()?;
    // The crate accepts a pair that is entirely Ed25519, so check both here.
    if key.algorithm() != KeyAlgorithm::SlhDsa || signature.algorithm() != KeyAlgorithm::SlhDsa {
        return None;
    }
    minisign::verify(key, &signature, Cursor::new(message), true, false, false).ok()?;
    signature.trusted_comment().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReleaseError {
    #[error("the release key is not a minisign 2 (SLH-DSA) public key")]
    Key,
    #[error("the signature is not valid for the release key")]
    Signature,
    #[error("the signature is for another product or version")]
    WrongRelease,
}

/// Verifies `SHA256SUMS.minisig2` (PROTOCOL.md, section 11).
///
/// `key_file` is the text of the public key file embedded in the binary. The key
/// also signs other software, so the product and the version must match.
pub fn verify_release(
    key_file: &str,
    sha256sums: &[u8],
    signature: &str,
    product: &str,
    version: &str,
) -> Result<(), ReleaseError> {
    let key = PublicKey::from_box(key_file.to_owned().into()).map_err(|_| ReleaseError::Key)?;
    if key.algorithm() != KeyAlgorithm::SlhDsa {
        return Err(ReleaseError::Key);
    }
    let comment = verify_slh_dsa(&key, sha256sums, signature).ok_or(ReleaseError::Signature)?;
    let only = |name: &str| {
        let mut values = comment
            .split_whitespace()
            .filter_map(|word| word.strip_prefix(name)?.strip_prefix('='));
        values.next().filter(|_| values.next().is_none())
    };
    if only("product") != Some(product) || only("version") != Some(version) {
        return Err(ReleaseError::WrongRelease);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTEXT: &str = "TSStoat/v1/test";

    fn sign_with(alg: KeyAlgorithm, data: &[u8], comment: &str) -> (PublicKey, String) {
        let pair = KeyPair::generate_unencrypted_keypair(alg).unwrap();
        let signature = minisign::sign(None, &pair.sk, data, Some(comment), None).unwrap();
        (pair.pk, signature.into_string())
    }

    #[test]
    fn account_signature_round_trip() {
        let key = AccountKey::generate().unwrap();
        let key = AccountKey::from_bytes(&key.to_bytes()).unwrap();
        let public = key.public().unwrap();
        let signature = key.sign(CONTEXT, b"data").unwrap();
        verify(&public, CONTEXT, b"data", &signature).unwrap();

        assert!(verify(&public, CONTEXT, b"Data", &signature).is_err());
        assert!(verify(&public, "TSStoat/v1/other", b"data", &signature).is_err());
        assert!(verify(&public, CONTEXT, b"data", "").is_err());
        assert!(verify(&public, CONTEXT, b"data", &"a".repeat(MAX_SIGNATURE + 1)).is_err());
        let other = AccountKey::generate().unwrap().public().unwrap();
        assert!(verify(&other, CONTEXT, b"data", &signature).is_err());
        // A valid signature with another trusted comment is refused.
        let message = tss_wire::signing::message(CONTEXT, b"data");
        let (pk, signature) = sign_with(KeyAlgorithm::SlhDsa, &message, "something else");
        let pk = pk.to_bytes().try_into().unwrap();
        assert!(verify(&pk, CONTEXT, b"data", &signature).is_err());
    }

    #[test]
    fn ed25519_is_refused_everywhere() {
        let message = tss_wire::signing::message(CONTEXT, b"data");
        let (pk, signature) = sign_with(KeyAlgorithm::Ed25519, &message, CONTEXT);
        let key = pk.to_bytes().try_into().unwrap();
        assert!(verify(&key, CONTEXT, b"data", &signature).is_err());

        let comment = "product=TSStoat version=1.0.0";
        let (pk, signature) = sign_with(KeyAlgorithm::Ed25519, b"sums", comment);
        let key_file = pk.to_box().unwrap().into_string();
        assert_eq!(
            verify_release(&key_file, b"sums", &signature, "TSStoat", "1.0.0"),
            Err(ReleaseError::Key)
        );
        let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        assert!(AccountKey::from_bytes(&pair.sk.to_bytes()).is_err());
        assert!(AccountKey::from_bytes(b"short").is_err());
    }

    #[test]
    fn release_needs_the_exact_product_and_version() {
        let check = |comment: &str| {
            let (pk, signature) = sign_with(KeyAlgorithm::SlhDsa, b"sums", comment);
            let key_file = pk.to_box().unwrap().into_string();
            assert_eq!(
                verify_release(&key_file, b"other", &signature, "TSStoat", "1.2.3"),
                Err(ReleaseError::Signature)
            );
            verify_release(&key_file, b"sums", &signature, "TSStoat", "1.2.3")
        };
        assert_eq!(check("product=TSStoat version=1.2.3"), Ok(()));
        assert_eq!(check("timestamp:1 version=1.2.3 product=TSStoat"), Ok(()));
        for wrong in [
            "product=Other version=1.2.3",
            "product=TSStoat version=1.2.30",
            "product=TSStoat",
            "product=TSStoat version=1.2.3 version=9.9.9",
            "xproduct=TSStoat version=1.2.3",
        ] {
            assert_eq!(check(wrong), Err(ReleaseError::WrongRelease), "{wrong}");
        }
        assert_eq!(
            verify_release("not a key", b"", "", "TSStoat", "1.2.3"),
            Err(ReleaseError::Key)
        );
    }

    #[test]
    fn embedded_release_key_is_slh_dsa() {
        let file = include_str!("../../../keys/release.minisign2.pub");
        let key = PublicKey::from_box(file.to_owned().into()).unwrap();
        assert_eq!(key.algorithm(), KeyAlgorithm::SlhDsa);
        assert_eq!(key.keynum(), 0xCEFA_A62E_8FF7_9B21u64.to_le_bytes());
    }
}
