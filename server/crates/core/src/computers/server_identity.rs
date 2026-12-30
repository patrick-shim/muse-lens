//! How a server shows a computer that is connected already which key it has for encryption.
//!
//! Both know the hash of the computer's own key: the server keeps it, and nobody else ever saw it.
//! With it the server vouches for its public key, over a connection that nobody vouched for yet.
//! Whoever sits between the two has another public key, so nothing that they hand on fits. The
//! computer gives nothing of its own away by asking.
use crate::{Error, Result, base::security::hash_token, computers::connecting::parse_credential};
use async_trait::async_trait;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

/// Both numbers are random and never used again: the computer picks one for each question.
pub type Nonce = [u8; 32];
/// SHA-256 of the public key of the server, in the form that a certificate has it.
pub type ServerKeyHash = [u8; 32];

/// On the answer of a server that also takes a sign-in and changes from its own pages when they are
/// shown with this key. No part of the body, as an earlier app refuses one that it does not know.
/// It counts only once the server vouched for its key.
pub const SCREENS: &str = "x-muselens-screens";

fn vouching(stored: &[u8], computer: Uuid, nonce: &Nonce, server: &ServerKeyHash) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(stored).expect("HMAC takes a key of any size");
    mac.update(b"muselens-server-key-v1\0");
    mac.update(computer.as_bytes());
    mac.update(nonce);
    mac.update(server);
    mac
}
/// What the server answers. `stored` is what `stored_hash` gives for the key of the computer.
pub fn vouch(stored: &[u8], computer: Uuid, nonce: &Nonce, server: &ServerKeyHash) -> [u8; 32] {
    vouching(stored, computer, nonce, server)
        .finalize()
        .into_bytes()
        .into()
}
/// Whether one of the answers is that of the server which knows this computer.
pub fn is_vouched(
    credential: &str,
    computer: Uuid,
    nonce: &Nonce,
    server: &ServerKeyHash,
    answers: &[String],
) -> bool {
    let stored = stored_hash(credential);
    answers.iter().any(|answer| {
        hex::decode(answer).is_ok_and(|answer| {
            vouching(&stored, computer, nonce, server)
                .verify_slice(&answer)
                .is_ok()
        })
    })
}
/// What a server keeps of the key of a computer. That of a computer which was accepted without a
/// code is the hash of the key alone, as its request carried it.
pub fn stored_hash(credential: &str) -> Vec<u8> {
    match parse_credential(credential) {
        Ok((_, key)) => key.hash().to_vec(),
        Err(_) => hash_token(credential),
    }
}
pub fn hash_of(text: &str) -> Result<[u8; 32]> {
    let bytes = hex::decode(text).ok().and_then(|it| it.try_into().ok());
    bytes.ok_or_else(|| Error::invalid("Request validation failed."))
}

/// Knows the hashes of the keys that computers have now.
#[async_trait]
pub trait ComputerKeys: Send + Sync {
    /// Usually one. None for a computer that is not connected.
    async fn stored(&self, computer: Uuid) -> Result<Vec<Vec<u8>>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computers::connecting::ConnectionKey;

    const COMPUTER: Uuid = Uuid::from_u128(0x11111111_2222_4333_8444_555555555555);

    #[test]
    fn only_the_server_that_knows_the_computer_can_vouch_for_its_own_key() {
        let accepted = ConnectionKey::new([7; 32]).credential(Uuid::from_u128(9));
        let by_code = format!("iga1.{COMPUTER}.{}", "f".repeat(48));
        for credential in [accepted, by_code] {
            let (nonce, server) = ([1; 32], [2; 32]);
            let answer = hex::encode(vouch(&stored_hash(&credential), COMPUTER, &nonce, &server));
            let fits = |credential: &str, computer, nonce, server, answer: &str| {
                is_vouched(credential, computer, nonce, server, &[answer.to_owned()])
            };
            assert!(fits(&credential, COMPUTER, &nonce, &server, &answer));
            // Somebody between the two has another key.
            assert!(!fits(&credential, COMPUTER, &nonce, &[3; 32], &answer));
            assert!(!fits(&credential, COMPUTER, &[3; 32], &server, &answer));
            assert!(!fits(&credential, Uuid::nil(), &nonce, &server, &answer));
            assert!(!fits("iga1.x.y", COMPUTER, &nonce, &server, &answer));
            for wrong in ["", "zz", &answer[2..], &"0".repeat(64)] {
                assert!(!fits(&credential, COMPUTER, &nonce, &server, wrong));
            }
            assert!(!is_vouched(&credential, COMPUTER, &nonce, &server, &[]));
        }
    }
}
