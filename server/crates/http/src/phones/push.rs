//! Notifications for a browser, as RFC 8291, 8188 and 8292 say. Only that browser can read
//! them; the service of its maker that carries them cannot.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as BASE64};
use muselens_core::{
    Error, Result,
    computers::phone_alarms::{Browser, Notice},
};
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    hmac::{HMAC_SHA256, Key, sign},
    rand::{SecureRandom, SystemRandom},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::json;
use std::time::Duration;
use url::Url;

/// The services of the makers of browsers. The server sends to nothing else, whatever a page
/// gives it.
const SERVICES: &[&str] = &[
    "push.apple.com",
    "fcm.googleapis.com",
    "push.services.mozilla.com",
    "notify.windows.com",
];
/// Whom a service may ask about this program. It names nobody of this house.
const CONTACT: &str = "mailto:muselens@example.com";
/// How long a service keeps a notification for a phone that is off.
const KEPT: Duration = Duration::from_secs(24 * 3600);
/// A signature may hold for one day at most.
const SIGNED: i64 = 12 * 3600;
const PATIENCE: Duration = Duration::from_secs(20);
const RECORD: u32 = 4096;

fn wrong(what: &str) -> Error {
    Error::invalid(what)
}
fn refused<E>(_: E) -> Error {
    Error::unavailable("The notification could not be sealed.")
}

/// The address and the keys that a page gave, when a notification can be sent there.
pub(crate) fn checked(browser: Browser) -> Result<Browser> {
    let address = Url::parse(&browser.endpoint)
        .ok()
        .filter(|url| {
            browser.endpoint.len() <= 1024 && url.scheme() == "https" && url.port().is_none()
        })
        .filter(|url| url.username().is_empty() && url.password().is_none())
        .and_then(|url| url.host_str().map(str::to_owned))
        .filter(|host| {
            let known = |service: &&str| {
                host.strip_suffix(*service)
                    .is_some_and(|before| before.is_empty() || before.ends_with('.'))
            };
            SERVICES.iter().any(known)
        });
    if address.is_none() {
        return Err(wrong("The address is not one of a push service."));
    }
    if key_of(&browser)?.len() != 65 || secret_of(&browser)?.len() != 16 {
        return Err(wrong("The keys of the browser are invalid."));
    }
    Ok(browser)
}
fn key_of(browser: &Browser) -> Result<Vec<u8>> {
    let key = BASE64.decode(browser.p256dh.trim_end_matches('='));
    key.map_err(|_| wrong("The key of the browser is invalid."))
}
fn secret_of(browser: &Browser) -> Result<Vec<u8>> {
    let secret = BASE64.decode(browser.auth.trim_end_matches('='));
    secret.map_err(|_| wrong("The secret of the browser is invalid."))
}

fn mac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let tag = sign(&Key::new(HMAC_SHA256, key), &parts.concat());
    let mut out = [0; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

/// One record of `aes128gcm`, sealed with what both sides know.
fn seal(
    shared: &[u8],
    (browser, secret): (&[u8], &[u8]),
    server: &[u8],
    salt: &[u8; 16],
    words: &[u8],
) -> Result<Vec<u8>> {
    let first = mac(secret, &[shared]);
    let input = mac(&first, &[b"WebPush: info\0", browser, server, &[1]]);
    let base = mac(salt, &[&input]);
    let key = mac(&base, &[b"Content-Encoding: aes128gcm\0", &[1]]);
    let nonce = mac(&base, &[b"Content-Encoding: nonce\0", &[1]]);
    let sealing = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key[..16]).map_err(refused)?);
    let mut nonce_now = [0; 12];
    nonce_now.copy_from_slice(&nonce[..12]);
    // The last record ends with a two.
    let mut record = [words, &[2]].concat();
    let nonce = Nonce::assume_unique_for_key(nonce_now);
    sealing
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut record)
        .map_err(refused)?;
    let length = u8::try_from(server.len()).map_err(refused)?;
    Ok([&salt[..], &RECORD.to_be_bytes(), &[length], server, &record].concat())
}

/// How a service answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sent {
    Taken,
    /// The browser no longer wants any, and never will at this address.
    Gone,
    /// It may work the next time.
    Failed,
}

/// The key that signs, and the way to the services.
pub(crate) struct Push {
    pair: EcdsaKeyPair,
    random: SystemRandom,
    http: reqwest::Client,
}
impl Push {
    /// A new key as text, for the one that is kept.
    pub(crate) fn fresh_key() -> Result<String> {
        let made =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new());
        Ok(BASE64.encode(made.map_err(refused)?.as_ref()))
    }
    pub(crate) fn new(key: &str) -> Result<Self> {
        let invalid = "The stored key of the notifications is invalid.";
        let random = SystemRandom::new();
        let key = BASE64.decode(key).map_err(|_| Error::conflict(invalid))?;
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &key, &random)
            .map_err(|_| Error::conflict(invalid))?;
        let http = reqwest::Client::builder()
            .timeout(PATIENCE)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .build()
            .map_err(|_| Error::unavailable("No connection to the push services can be made."))?;
        Ok(Self { pair, random, http })
    }
    /// What a browser is given to know this server by.
    pub(crate) fn public_key(&self) -> String {
        BASE64.encode(self.pair.public_key().as_ref())
    }
    fn signature(&self, address: &Url, now: i64) -> Result<String> {
        let part = |value: serde_json::Value| BASE64.encode(value.to_string());
        let signed = format!(
            "{}.{}",
            part(json!({"typ": "JWT", "alg": "ES256"})),
            part(
                json!({"aud": address.origin().ascii_serialization(), "exp": now + SIGNED, "sub": CONTACT})
            )
        );
        let tag = self
            .pair
            .sign(&self.random, signed.as_bytes())
            .map_err(refused)?;
        Ok(format!(
            "vapid t={signed}.{}, k={}",
            BASE64.encode(tag.as_ref()),
            self.public_key()
        ))
    }
    fn sealed(&self, browser: &Browser, words: &[u8]) -> Result<Vec<u8>> {
        let (key, secret) = (key_of(browser)?, secret_of(browser)?);
        let mine = EphemeralPrivateKey::generate(&ECDH_P256, &self.random).map_err(refused)?;
        let shown = mine.compute_public_key().map_err(refused)?;
        let mut salt = [0; 16];
        self.random.fill(&mut salt).map_err(refused)?;
        let theirs = UnparsedPublicKey::new(&ECDH_P256, &key);
        agree_ephemeral(mine, &theirs, |shared| {
            seal(shared, (&key, &secret), shown.as_ref(), &salt, words)
        })
        .map_err(refused)?
    }
    pub(crate) async fn send(&self, browser: &Browser, notice: &Notice) -> Result<Sent> {
        let words = serde_json::to_vec(notice).map_err(refused)?;
        let address =
            Url::parse(&browser.endpoint).map_err(|_| wrong("The address is invalid."))?;
        let signature = self.signature(&address, chrono::Utc::now().timestamp())?;
        let answer = self
            .http
            .post(address)
            .header("authorization", signature)
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .header("ttl", KEPT.as_secs())
            .header("urgency", "high")
            .body(self.sealed(browser, &words)?)
            .send()
            .await;
        let sent = match &answer {
            Ok(answer) if answer.status().is_success() => Sent::Taken,
            Ok(answer) if matches!(answer.status().as_u16(), 404 | 410) => Sent::Gone,
            _ => Sent::Failed,
        };
        if sent == Sent::Failed {
            // The address of a phone is a secret, so it does not come into the log.
            let status = answer.as_ref().ok().map(|answer| answer.status().as_u16());
            let timeout = answer
                .as_ref()
                .err()
                .is_some_and(reqwest::Error::is_timeout);
            tracing::warn!(
                event = "phone_not_reached",
                status_code = status,
                timed_out = timeout,
                "A push service did not take a notification"
            );
        }
        Ok(sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as Verifying};

    fn bytes(text: &str) -> Vec<u8> {
        BASE64.decode(text).unwrap()
    }
    fn browser(endpoint: &str) -> Browser {
        Browser {
            endpoint: endpoint.into(),
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        }
    }

    /// The example of RFC 8291, appendix A.
    #[test]
    fn a_notification_is_sealed_as_the_standard_says() {
        let to = browser("https://push.example");
        let sealed = seal(
            &bytes("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"),
            (&key_of(&to).unwrap(), &secret_of(&to).unwrap()),
            &bytes("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"),
            &bytes("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap(),
            b"When I grow up, I want to be a watermelon",
        )
        .unwrap();
        assert_eq!(
            BASE64.encode(sealed),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn the_signature_holds_and_names_only_the_service() {
        let key = Push::fresh_key().unwrap();
        let push = Push::new(&key).unwrap();
        assert_eq!(push.public_key(), Push::new(&key).unwrap().public_key());
        let to = browser("https://web.push.apple.com/secret-part");
        let signature = push
            .signature(&Url::parse(&to.endpoint).unwrap(), 1_000)
            .unwrap();
        let token = signature
            .strip_prefix("vapid t=")
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        let (signed, tag) = token.rsplit_once('.').unwrap();
        Verifying::new(&ECDSA_P256_SHA256_FIXED, bytes(&push.public_key()))
            .verify(signed.as_bytes(), &bytes(tag))
            .unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&bytes(signed.split_once('.').unwrap().1)).unwrap();
        assert_eq!(
            claims,
            json!({"aud": "https://web.push.apple.com", "exp": 1_000 + SIGNED, "sub": CONTACT})
        );
        // Two times the same words are not the same bytes.
        assert_ne!(
            push.sealed(&to, b"a").unwrap(),
            push.sealed(&to, b"a").unwrap()
        );
        assert!(Push::new("nothing").is_err());
    }

    #[test]
    fn only_the_services_of_browsers_are_addressed() {
        for good in [
            "https://web.push.apple.com/a",
            "https://fcm.googleapis.com/fcm/send/a:b",
            "https://updates.push.services.mozilla.com/wpush/v2/a",
            "https://wns2-sg2p.notify.windows.com/w/?token=a",
        ] {
            assert!(checked(browser(good)).is_ok(), "{good}");
        }
        for wrong in [
            "http://web.push.apple.com/a",
            "https://web.push.apple.com:8443/a",
            "https://web.push.apple.com.example/a",
            "https://notfcm.googleapis.com/a",
            "https://a@fcm.googleapis.com/a",
            "https://10.0.0.1/a",
            "https://localhost/a",
            "",
        ] {
            assert!(checked(browser(wrong)).is_err(), "{wrong}");
        }
        for (key, auth) in [
            ("", "BTBZMqHH6r4Tts7J_aSIgg"),
            ("BCVx", "BTBZMqHH6r4Tts7J_aSIgg"),
            ("%", "%"),
        ] {
            let to = Browser {
                p256dh: key.into(),
                auth: auth.into(),
                ..browser("https://web.push.apple.com/a")
            };
            assert!(checked(to).is_err());
        }
    }
}
