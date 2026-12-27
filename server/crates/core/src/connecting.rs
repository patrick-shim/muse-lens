//! Connecting a computer without a code: the six digits both sides show, the states of a
//! request, and the name of the computer.
use crate::{
    Error, Result,
    limits::{COMPUTER_NAME_CHARS, CONNECTION_REQUEST_LIFETIME, CONNECTION_REQUESTS_WAITING},
    profiles::folder_identity,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{fmt, sync::LazyLock};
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

/// The number that the app and the server page show.
pub fn six_digits(request: Uuid, key_hash: &[u8; 32]) -> String {
    let digest = Sha256::new()
        .chain_update(b"muselens-connect-v1\0")
        .chain_update(request.as_bytes())
        .chain_update(key_hash)
        .finalize();
    let number = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    format!("{:06}", number % 1_000_000)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestState {
    Waiting,
    /// Accepted as this computer.
    Accepted(Uuid),
    Declined,
    Expired,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Accept,
    Decline,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Create the connection, or remove the request.
    Apply,
    /// The same answer was given before. Return the same result.
    AlreadyDone,
    /// The request ended in another way and cannot be answered any more.
    TooLate,
}
/// The state now. Only a waiting request can expire.
pub fn state_at(stored: RequestState, asked_at: DateTime<Utc>, now: DateTime<Utc>) -> RequestState {
    let lived = (now - asked_at).to_std().unwrap_or_default();
    if stored == RequestState::Waiting && lived >= CONNECTION_REQUEST_LIFETIME {
        RequestState::Expired
    } else {
        stored
    }
}
/// What pressing a button does in the state from [`state_at`].
pub fn answer(state: RequestState, answer: Answer) -> Outcome {
    match (state, answer) {
        (RequestState::Waiting, _) => Outcome::Apply,
        (RequestState::Accepted(_), Answer::Accept) | (RequestState::Declined, Answer::Decline) => {
            Outcome::AlreadyDone
        }
        _ => Outcome::TooLate,
    }
}
/// Whether another request may wait. `waiting` excludes expired ones. Repeating a request
/// that already waits is not another one.
pub fn may_ask(waiting: usize, repeated: bool) -> bool {
    repeated || waiting < CONNECTION_REQUESTS_WAITING
}

/// Control, direction and other invisible characters.
static HIDDEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}]").expect("constant Unicode categories"));

fn shortened(name: &str, chars: usize) -> String {
    let name: String = name.trim().chars().take(chars).collect();
    name.trim_end().to_owned()
}
/// An untrusted name for the screen: no control or direction characters, single spaces
/// and at most 64 characters. Empty when nothing readable is left.
pub fn shown_name(name: &str) -> String {
    let spaced = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let readable = HIDDEN.replace_all(&spaced, "");
    shortened(&readable, COMPUTER_NAME_CHARS)
}
/// Whether to ask if this is the computer that was connected before.
pub fn same_name(a: &str, b: &str) -> bool {
    let key = |name| folder_identity(&shown_name(name));
    !key(a).is_empty() && key(a) == key(b)
}
/// The name for another computer: unchanged when free, otherwise with a number.
pub fn numbered_name(name: &str, taken: &[&str]) -> String {
    let name = shown_name(name);
    let free = |wanted: &str| !taken.iter().any(|other| same_name(wanted, other));
    if free(&name) {
        return name;
    }
    let mut number = 2;
    loop {
        let tail = format!(" {number}");
        let wanted = shortened(&name, COMPUTER_NAME_CHARS - tail.len()) + &tail;
        if free(&wanted) {
            return wanted;
        }
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: Uuid = Uuid::from_u128(0x11111111_2222_4333_8444_555555555555);
    const COMPUTER: Uuid = Uuid::from_u128(7);
    fn key() -> ConnectionKey {
        ConnectionKey::new(std::array::from_fn(|n| n as u8))
    }
    fn time(second: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(second, 0).unwrap()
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
    fn a_waiting_request_lives_ten_minutes() {
        use RequestState::*;
        for (stored, now, expected) in [
            (Waiting, 0, Waiting),
            (Waiting, 599, Waiting),
            (Waiting, 600, Expired),
            (Waiting, 100_000, Expired),
            // The server clock was set back.
            (Waiting, -5, Waiting),
            (Accepted(COMPUTER), 100_000, Accepted(COMPUTER)),
            (Declined, 100_000, Declined),
            (Expired, 0, Expired),
        ] {
            assert_eq!(state_at(stored, time(0), time(now)), expected);
        }
    }
    #[test]
    fn every_answer_in_every_state() {
        use {Answer::*, Outcome::*, RequestState::*};
        for (state, accept, decline) in [
            (Waiting, Apply, Apply),
            (Accepted(COMPUTER), AlreadyDone, TooLate),
            (Declined, TooLate, AlreadyDone),
            (Expired, TooLate, TooLate),
        ] {
            assert_eq!(answer(state, Accept), accept);
            assert_eq!(answer(state, Decline), decline);
        }
    }
    #[test]
    fn five_requests_wait_at_once() {
        assert!(may_ask(0, false) && may_ask(4, false));
        assert!(!may_ask(5, false) && !may_ask(6, false));
        assert!(may_ask(5, true));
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
    fn another_computer_gets_a_number() {
        assert_eq!(numbered_name("Mac", &[]), "Mac");
        assert_eq!(numbered_name("Mac", &["PC", "mac"]), "Mac 2");
        assert_eq!(numbered_name("Mac", &["Mac", "MAC 2", "Mac 4"]), "Mac 3");
        let long = "界".repeat(64);
        assert_eq!(
            numbered_name(&long, &[&long]),
            format!("{} 2", "界".repeat(62))
        );
    }
}
