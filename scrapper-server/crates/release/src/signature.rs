//! Ed25519 signatures of a manifest with the suite's own key.
use crate::{Refused, Result};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};

/// Public halves of the publishing keys, in hexadecimal. A program accepts a release signed
/// by any of them. How to replace a key: operations/README.md, "The publishing key". An empty list accepts nothing.
pub const TRUSTED_KEYS: &[&str] =
    &["7898e43777b55fcbda43a438ec4f248b22103f6ac66a2e0c31225f2adaa6976f"];

/// Keeps a signature of a manifest from being valid for anything else.
/// The installed 0.00.12 knows only this one, so 0.00.13 still signs with it.
const CONTEXT: &[u8] = b"scrapper release manifest 1\0";
/// Releases after 0.00.13 are signed with this one. 0.00.14 removes the other.
const NEXT_CONTEXT: &[u8] = b"muselens release manifest 1\0";

fn message(context: &[u8], manifest: &[u8]) -> Vec<u8> {
    [context, manifest].concat()
}

#[derive(Clone)]
pub struct TrustedKeys(Vec<VerifyingKey>);

impl TrustedKeys {
    pub fn built_in() -> Result<Self> {
        Self::from_hex(TRUSTED_KEYS)
    }
    pub fn from_hex(keys: &[&str]) -> Result<Self> {
        let keys = keys
            .iter()
            .map(|key| {
                let mut bytes = [0; 32];
                hex::decode_to_slice(key.trim(), &mut bytes).map_err(|_| Refused::NoKey)?;
                VerifyingKey::from_bytes(&bytes).map_err(|_| Refused::NoKey)
            })
            .collect::<Result<Vec<_>>>()?;
        if keys.is_empty() {
            return Err(Refused::NoKey);
        }
        Ok(Self(keys))
    }
    pub(crate) fn check(&self, manifest: &[u8], signature: &str) -> Result<()> {
        let mut bytes = [0; 64];
        hex::decode_to_slice(signature.trim(), &mut bytes).map_err(|_| Refused::Signature)?;
        let signature = Signature::from_bytes(&bytes);
        let known = [CONTEXT, NEXT_CONTEXT].map(|context| message(context, manifest));
        if self.0.iter().any(|key| {
            known
                .iter()
                .any(|message| key.verify_strict(message, &signature).is_ok())
        }) {
            Ok(())
        } else {
            Err(Refused::Signature)
        }
    }
}

/// The private half. Only the publishing tool holds one.
pub struct Signer(SigningKey);

impl Signer {
    pub fn new() -> Self {
        Self(SigningKey::from_bytes(&rand::random()))
    }
    pub fn from_hex(secret: &str) -> Result<Self> {
        let mut bytes = [0; 32];
        hex::decode_to_slice(secret.trim(), &mut bytes).map_err(|_| Refused::NoKey)?;
        Ok(Self(SigningKey::from_bytes(&bytes)))
    }
    pub fn secret_hex(&self) -> String {
        hex::encode(self.0.to_bytes())
    }
    pub fn public_hex(&self) -> String {
        hex::encode(self.0.verifying_key().to_bytes())
    }
    pub fn sign(&self, manifest: &[u8]) -> String {
        hex::encode(self.0.sign(&message(CONTEXT, manifest)).to_bytes())
    }
}

impl Default for Signer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_manifest_and_a_known_key_pass() {
        let signer = Signer::new();
        let keys = TrustedKeys::from_hex(&[&Signer::new().public_hex(), &signer.public_hex()]);
        let keys = keys.unwrap();
        let signature = signer.sign(b"release");
        keys.check(b"release", &format!("{signature}\n")).unwrap();
        let next = signer.0.sign(&message(NEXT_CONTEXT, b"release"));
        keys.check(b"release", &hex::encode(next.to_bytes()))
            .unwrap();
        assert!(keys.check(b"release ", &signature).is_err());
        assert!(keys.check(b"release", "").is_err());
        assert!(keys.check(b"release", &"0".repeat(128)).is_err());
        assert!(
            keys.check(b"release", &Signer::new().sign(b"release"))
                .is_err()
        );
        // A signature over the bare bytes, made for another purpose, is not one of ours.
        let bare = hex::encode(signer.0.sign(b"release").to_bytes());
        assert!(keys.check(b"release", &bare).is_err());
    }

    #[test]
    fn a_stored_key_signs_the_same_and_no_key_accepts_nothing() {
        let signer = Signer::new();
        let again = Signer::from_hex(&signer.secret_hex()).unwrap();
        assert_eq!(signer.public_hex(), again.public_hex());
        assert!(matches!(TrustedKeys::from_hex(&[]), Err(Refused::NoKey)));
        assert!(TrustedKeys::from_hex(&["not a key"]).is_err());
        // Every key that ships is readable.
        let readable = |key: &&str| TrustedKeys::from_hex(&[key]).is_ok();
        assert!(TRUSTED_KEYS.iter().all(readable));
    }

    #[test]
    fn a_release_that_knows_both_keys_leads_to_the_next_key() {
        let (lost, next) = (Signer::new(), Signer::new());
        let before = TrustedKeys::from_hex(&[&lost.public_hex()]).unwrap();
        let between = TrustedKeys::from_hex(&[&lost.public_hex(), &next.public_hex()]).unwrap();
        before.check(b"between", &lost.sign(b"between")).unwrap();
        between.check(b"after", &next.sign(b"after")).unwrap();
        // Whoever missed the release between the two cannot go on.
        assert!(before.check(b"after", &next.sign(b"after")).is_err());
    }

    #[test]
    fn what_ships_knows_a_key_and_refuses_every_other() {
        let keys = TrustedKeys::built_in().unwrap();
        let signature = Signer::new().sign(b"release");
        assert!(matches!(
            keys.check(b"release", &signature),
            Err(Refused::Signature)
        ));
    }
}
