//! Connecting a computer without a code: the six digits both sides show, who answers, and the
//! name of the computer. How long and how many requests wait is in `sql/compact/connections.sql`.
use crate::{
    Error, Result,
    base::refusals::Refusal,
    computers::numbers::Numbers,
    contracts::computers::{ConnectedComputer, ConnectionAsk, ConnectionReply, WaitingComputer},
    names::{
        computer_names::{is_placeholder, shown_name},
        profiles::folder_identity,
    },
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::fmt;
use uuid::Uuid;

/// The random key an app keeps in the protected store of its system. It has no readable
/// Debug form.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectionKey([u8; 32]);
impl ConnectionKey {
    /// The caller provides 32 random bytes.
    pub fn new(random: [u8; 32]) -> Self {
        Self(random)
    }
    /// The only thing about the key that a request contains.
    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0).into()
    }
    /// `iga2.{request ID}.{key}`, the key in unpadded URL-safe Base64.
    pub fn credential(&self, request: Uuid) -> String {
        format!("iga2.{request}.{}", URL_SAFE_NO_PAD.encode(self.0))
    }
}
impl fmt::Debug for ConnectionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ConnectionKey(hidden)")
    }
}
/// Request ID and key of an `iga2` credential.
pub fn parse_credential(text: &str) -> Result<(Uuid, ConnectionKey)> {
    let read = || {
        let mut parts = text.splitn(3, '.');
        let _version = parts.next()?;
        let request = Uuid::parse_str(parts.next()?).ok()?;
        let key = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
        let key = ConnectionKey::new(key.try_into().ok()?);
        // Only the exact spelling counts, so one key has one credential.
        (key.credential(request) == text).then_some((request, key))
    };
    read().ok_or_else(|| Error::unauthorized("Malformed computer credential."))
}

/// The number that the app and the server page show when one of them does not know encryption.
/// Otherwise it is that of `numbers`.
pub fn six_digits(request: Uuid, key_hash: &[u8; 32]) -> String {
    let digest = Sha256::new()
        .chain_update(b"muselens-connect-v1\0")
        .chain_update(request.as_bytes())
        .chain_update(key_hash)
        .finalize();
    six_of(&digest)
}
pub(super) fn six_of(digest: &[u8]) -> String {
    let number = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    format!("{:06}", number % 1_000_000)
}

/// Beside the capabilities of a computer: which machine it is, so that it is known again after its
/// system was installed anew. It says who asks and permits nothing.
pub const MACHINE: &str = "machine";
/// Beside the capabilities of a computer: what its system calls it. It takes the place of a name
/// that an earlier app gave, and of no other.
pub const COMPUTER_NAME: &str = "computer_name";
/// A computer whose app runs asks three times a minute which profiles are its own.
pub const HEARD_WITHIN: i64 = 60;

/// What is told of the number that a machine has from its maker. The number itself stays there.
/// Nothing for one that many machines have, as their maker never filled it in.
pub fn machine_hash(number: &str) -> Option<String> {
    let number = Uuid::parse_str(number.trim()).ok()?;
    let bytes = number.as_bytes();
    let filler = bytes.iter().all(|byte| *byte == bytes[0]);
    // Delivered by several makers of boards just as it is.
    let known = number == Uuid::from_u128(0x03000200_0400_0500_0006_000700080009);
    (!filler && !known).then(|| {
        let digest = Sha256::new()
            .chain_update(b"muselens-machine-v1\0")
            .chain_update(bytes)
            .finalize();
        hex::encode(digest)
    })
}
/// What a computer said, if it can be that.
pub fn told_machine(capabilities: &serde_json::Value) -> Option<&str> {
    let hash = capabilities[MACHINE].as_str()?;
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    (hash.len() == 64 && hash.bytes().all(hex)).then_some(hash)
}
/// The name for a computer that has only a placeholder until now.
pub fn better_name(now: &str, capabilities: &serde_json::Value) -> Option<String> {
    let told = shown_name(capabilities[COMPUTER_NAME].as_str()?);
    (is_placeholder(now) && !told.is_empty() && !is_placeholder(&told)).then_some(told)
}

/// Where a computer asks to be connected, and hears the answer.
#[async_trait]
pub trait ConnectionDesk: Send + Sync {
    /// Asking again with the same request and key changes nothing. A computer that said a number
    /// needs `numbers`, or only hears of a request that is there already.
    async fn ask(
        &self,
        asked: &ConnectionAsk,
        numbers: Option<&Numbers>,
    ) -> Result<ConnectionReply>;
    async fn state(&self, request: Uuid, key_sha256: &[u8; 32]) -> Result<ConnectionReply>;
    /// The computer asks no longer. One that was accepted already hears that instead.
    async fn withdraw(&self, request: Uuid, key_sha256: &[u8; 32]) -> Result<ConnectionReply>;
}
/// Where the owner answers.
#[async_trait]
pub trait ComputerDesk: Send + Sync {
    async fn computers(&self) -> Result<(Vec<WaitingComputer>, Vec<ConnectedComputer>)>;
    /// `same`: it is that known computer, whose old key ends. Without it the machine decides
    /// whether it is one that was connected before. Returns the computer.
    async fn accept(&self, request: Uuid, same: Option<Uuid>, who: &str) -> Result<Uuid>;
    async fn decline(&self, request: Uuid, who: &str) -> Result<()>;
}
/// The request expired, or it was answered in the other way before.
pub fn request_ended() -> Error {
    Error::refused(Refusal::ConnectionEnded, "The connection request ended.")
}

/// Whether to ask if this is the computer that was connected before.
pub fn same_name(a: &str, b: &str) -> bool {
    let key = |name| folder_identity(&shown_name(name));
    !key(a).is_empty() && key(a) == key(b)
}
/// Whether a computer that was connected as `known` may be the one that now asks as `name`. A
/// name that was in use got a number.
pub fn before_under(name: &str, known: &str) -> bool {
    let plain = known
        .rsplit_once(' ')
        .filter(|(_, number)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .map(|(plain, _)| plain);
    same_name(name, known) || plain.is_some_and(|plain| same_name(name, plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: Uuid = Uuid::from_u128(0x11111111_2222_4333_8444_555555555555);
    fn key() -> ConnectionKey {
        ConnectionKey::new(std::array::from_fn(|n| n as u8))
    }

    #[test]
    fn a_machine_is_known_by_its_number_unless_many_have_the_same() {
        let one = machine_hash(" 564D8F3E-1C2B-4A5D-9E8F-0A1B2C3D4E5F\n").unwrap();
        let again = machine_hash("564d8f3e-1c2b-4a5d-9e8f-0a1b2c3d4e5f");
        assert_eq!(again.as_deref(), Some(&*one));
        assert_eq!(
            told_machine(&serde_json::json!({MACHINE: one})),
            Some(&*one)
        );
        for none in [
            "",
            "not a number",
            "00000000-0000-0000-0000-000000000000",
            "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
            "03000200-0400-0500-0006-000700080009",
        ] {
            assert_eq!(machine_hash(none), None, "{none}");
        }
        for wrong in [
            serde_json::json!({}),
            serde_json::json!({MACHINE: "A".repeat(64)}),
        ] {
            assert_eq!(told_machine(&wrong), None);
        }
    }
    #[test]
    fn six_digits_match_the_fixed_example() {
        assert_eq!(six_digits(REQUEST, &key().hash()), "437410");
    }
    #[test]
    fn six_digits_keep_leading_zeros_and_depend_on_both_parts() {
        let hash = key().hash();
        let numbers: Vec<_> = (0..200)
            .map(|n| six_digits(Uuid::from_u128(n), &hash))
            .collect();
        assert!(
            numbers
                .iter()
                .all(|n| n.len() == 6 && n.bytes().all(|c| c.is_ascii_digit()))
        );
        assert!(numbers.iter().any(|n| n.starts_with('0')));
        assert_ne!(numbers[0], numbers[1]);
        assert_ne!(six_digits(REQUEST, &[0; 32]), six_digits(REQUEST, &hash));
    }
    #[test]
    fn a_credential_returns_the_same_request_and_key() {
        let text = key().credential(REQUEST);
        assert_eq!(
            text,
            "iga2.11111111-2222-4333-8444-555555555555.AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"
        );
        assert_eq!(parse_credential(&text).unwrap(), (REQUEST, key()));
    }
    #[test]
    fn a_damaged_credential_is_refused_without_showing_it() {
        let good = key().credential(REQUEST);
        for text in [
            String::new(),
            good.replace("iga2", "iga1"),
            good.replace("-", ""),
            good.replace("11111111", "11111111 "),
            format!("{good}."),
            format!("{good}="),
            format!("{good}AA"),
            good[..good.len() - 1].to_owned(),
            // The last character carries two bits that must be zero.
            format!("{}9", &good[..good.len() - 1]),
        ] {
            let error = parse_credential(&text).unwrap_err();
            assert_eq!(error.kind, crate::ErrorKind::Unauthorized, "{text}");
            assert!(!error.to_string().contains("AAEC"));
        }
        assert_eq!(format!("{:?}", key()), "ConnectionKey(hidden)");
    }
    #[test]
    fn names_are_shown_without_control_and_direction_characters() {
        for (name, expected) in [
            ("거실 맥", "거실 맥"),
            ("  MacBook\t\nPro ", "MacBook Pro"),
            ("safe\u{202e}gpj.exe\u{2066}", "safegpj.exe"),
            ("a\u{200b}\u{feff}b\u{0}\u{85}c\u{2028}d", "ab c d"),
            ("\u{202e}\u{200f}", ""),
            ("", ""),
        ] {
            assert_eq!(shown_name(name), expected);
        }
        assert_eq!(shown_name(&"界".repeat(100)), "界".repeat(64));
        let spaced = format!("{} b", "a".repeat(63));
        assert_eq!(shown_name(&spaced), "a".repeat(63));
    }
    #[test]
    fn the_same_name_ignores_case_and_unicode_form() {
        assert!(same_name("Café Mac", "CAFE\u{301} mac"));
        assert!(same_name(" Mac  Pro", "mac pro"));
        assert!(!same_name("Mac", "Mac 2"));
        assert!(!same_name("", ""));
    }
    #[test]
    fn a_computer_is_found_under_its_numbered_name_too() {
        assert!(before_under("Mac", "MAC") && before_under("Mac", "Mac 2"));
        assert!(before_under("Mac 2", "Mac 2"));
        assert!(!before_under("Mac 2", "Mac") && !before_under("Mac", "Mac mini"));
        assert!(!before_under("", " 2"));
    }
}
