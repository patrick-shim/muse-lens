//! The six digits of a computer and a server that both know encryption. They also depend on the
//! key of the encrypted connection, so somebody between the two shows other digits than the owner
//! sees on the server.
//!
//! Six digits alone could be tried out. So the server picks its number first and shows only the
//! hash of it, then the computer picks one, then the server shows its own. Nobody can choose a
//! number after having seen the other, and each try costs a request that the server counts.
use crate::{
    Error, Result, base::security::random_bytes, computers::server_identity::ServerKeyHash,
};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

/// Picked for one request.
pub type Number = [u8; 32];
/// Beside the capabilities of a request, where only the server puts it.
const KEPT: &str = "connecting";

/// What the server shows of its number before it knows that of the computer.
pub fn sealed(offer: Uuid, number: &Number) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"muselens-number-v1\0")
        .chain_update(offer.as_bytes())
        .chain_update(number)
        .finalize()
        .into()
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbers {
    pub computer: Number,
    pub server: Number,
    pub key: ServerKeyHash,
}
impl Numbers {
    /// What the app and the server page show.
    pub fn digits(&self, request: Uuid, key_hash: &[u8; 32]) -> String {
        let digest = Sha256::new()
            .chain_update(b"muselens-connect-v2\0")
            .chain_update(request.as_bytes())
            .chain_update(key_hash)
            .chain_update(self.key)
            .chain_update(self.computer)
            .chain_update(self.server)
            .finalize();
        super::connecting::six_of(&digest)
    }
    /// Keeps the numbers with the request. Whatever a computer says there itself goes.
    pub fn keep(numbers: Option<&Self>, capabilities: &mut serde_json::Value) {
        let Some(all) = capabilities.as_object_mut() else {
            return;
        };
        all.remove(KEPT);
        if let Some(numbers) = numbers {
            let text = [numbers.computer, numbers.server, numbers.key].map(hex::encode);
            all.insert(KEPT.into(), text.to_vec().into());
        }
    }
    pub fn kept(capabilities: &serde_json::Value) -> Result<Option<Self>> {
        let broken = || Error::broken("Stored connection data is invalid.");
        let Some(kept) = capabilities.get(KEPT) else {
            return Ok(None);
        };
        let one = |place: usize| -> Option<[u8; 32]> {
            hex::decode(kept.get(place)?.as_str()?)
                .ok()?
                .try_into()
                .ok()
        };
        let read = || {
            Some(Self {
                computer: one(0)?,
                server: one(1)?,
                key: one(2)?,
            })
        };
        read().map(Some).ok_or_else(broken)
    }
}

/// So many requests in this time are enough for every home, and far too few to try out digits.
const MOST: usize = 30;
const WITHIN: Duration = Duration::from_secs(600);
/// The computer answers at once.
const LASTS: Duration = Duration::from_secs(120);

struct Offer {
    id: Uuid,
    number: Number,
    made_at: Instant,
    taken: bool,
}
/// The numbers that this server picked and nobody used yet. A server that starts again forgets
/// them, and the computer asks anew.
pub struct Offers {
    pub key: ServerKeyHash,
    made: Mutex<VecDeque<Offer>>,
}
impl Offers {
    pub fn new(key: ServerKeyHash) -> Self {
        Self {
            key,
            made: Mutex::default(),
        }
    }
    /// The offer and what may be shown of it. None after too many.
    pub fn make(&self) -> Option<(Uuid, [u8; 32])> {
        self.make_at(Instant::now())
    }
    fn make_at(&self, now: Instant) -> Option<(Uuid, [u8; 32])> {
        let mut made = self.made.lock().ok()?;
        while made
            .front()
            .is_some_and(|one| now.duration_since(one.made_at) >= WITHIN)
        {
            made.pop_front();
        }
        if made.len() >= MOST {
            return None;
        }
        let (id, number) = (Uuid::new_v4(), random_bytes());
        made.push_back(Offer {
            id,
            number,
            made_at: now,
            taken: false,
        });
        Some((id, sealed(id, &number)))
    }
    /// The number, once.
    pub fn take(&self, offer: Uuid) -> Option<Number> {
        self.take_at(offer, Instant::now())
    }
    fn take_at(&self, offer: Uuid, now: Instant) -> Option<Number> {
        let mut made = self.made.lock().ok()?;
        let one = made.iter_mut().find(|one| one.id == offer)?;
        let good = !one.taken && now.duration_since(one.made_at) < LASTS;
        one.taken = true;
        good.then_some(one.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: Uuid = Uuid::from_u128(0x11111111_2222_4333_8444_555555555555);
    fn numbers() -> Numbers {
        Numbers {
            computer: [1; 32],
            server: [2; 32],
            key: [3; 32],
        }
    }

    #[test]
    fn the_digits_depend_on_everything_that_both_sides_know() {
        let digits = numbers().digits(REQUEST, &[4; 32]);
        assert_eq!(digits, "169438");
        for other in [
            Numbers {
                computer: [9; 32],
                ..numbers()
            },
            Numbers {
                server: [9; 32],
                ..numbers()
            },
            // Somebody between has another key.
            Numbers {
                key: [9; 32],
                ..numbers()
            },
        ] {
            assert_ne!(other.digits(REQUEST, &[4; 32]), digits);
        }
        assert_ne!(numbers().digits(REQUEST, &[9; 32]), digits);
        assert_ne!(numbers().digits(Uuid::nil(), &[4; 32]), digits);
    }
    #[test]
    fn only_the_server_says_which_numbers_a_request_has() {
        let mut said = serde_json::json!({"browsers": ["webkit"]});
        assert_eq!(Numbers::kept(&said).unwrap(), None);
        Numbers::keep(Some(&numbers()), &mut said);
        assert_eq!(Numbers::kept(&said).unwrap(), Some(numbers()));
        // What a computer brought along itself.
        Numbers::keep(None, &mut said);
        assert_eq!(said, serde_json::json!({"browsers": ["webkit"]}));
        assert!(Numbers::kept(&serde_json::json!({KEPT: ["00"]})).is_err());
    }
    #[test]
    fn an_offer_is_good_once_and_soon_and_there_are_not_many() {
        let (offers, now) = (Offers::new([3; 32]), Instant::now());
        let (offer, shown) = offers.make_at(now).unwrap();
        assert_eq!(offers.take_at(Uuid::nil(), now), None);
        let number = offers.take_at(offer, now).unwrap();
        assert_eq!(sealed(offer, &number), shown);
        assert_eq!(offers.take_at(offer, now), None);
        let (late, _) = offers.make_at(now).unwrap();
        assert_eq!(offers.take_at(late, now + LASTS), None);
        for _ in 2..MOST {
            assert!(offers.make_at(now).is_some());
        }
        assert!(offers.make_at(now).is_none());
        assert!(offers.make_at(now + WITHIN).is_some());
    }
}
