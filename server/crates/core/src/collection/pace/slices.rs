//! After fifty posts a computer does nothing on Instagram for one to two hours. They are added up over
//! the profiles, so that several with a few new posts each are collected one after the other.
//! The server keeps the count, so a new start of an app or of the server changes nothing in it.
use super::*;
use sha2::{Digest, Sha256};

/// So many posts of one computer, whosever they are, and then a rest. As many as one visit takes.
pub const AT_A_TIME: i64 = crate::collection::visit::POSTS_IN_ONE_VISIT;
/// How long that rest is, at least and at most. It begins when the last post is allowed, which is
/// still to be opened and read, so at least an hour is left of it.
pub const LONG_REST: (i64, i64) = (65 * 60, 120 * 60);
/// A computer that opened nothing for so long has rested, for whatever reason.
const RESTED: i64 = 60 * 60;
/// So long it is known when the last long rest began, for the rota, which gives the computer
/// another profile then: its app may have been closed all the while, or have opened a post
/// before it asked.
const REMEMBERED: i64 = 3 * 24 * 60 * 60;

/// How far one computer is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slice {
    /// Posts since its last rest.
    opened: i64,
    /// When the last of them was allowed.
    last: i64,
    /// Until when it rests.
    until: Option<i64>,
    /// When its last long rest began. Nothing here reads it: it is for the rota.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rested: Option<i64>,
}
pub type Slices = BTreeMap<Uuid, Slice>;

impl Slice {
    /// When its last post was allowed.
    pub(super) fn last(&self) -> i64 {
        self.last
    }
    #[cfg(test)]
    pub(super) fn opened(&self) -> i64 {
        self.opened
    }
    /// When its last long rest began, whether that is over or not.
    pub fn rest_began(&self) -> Option<i64> {
        self.rested
    }
    /// Until when it rests now.
    pub fn rests_until(&self, now: i64) -> Option<i64> {
        self.until.filter(|until| *until > now)
    }
}

impl LoginPace {
    /// Add how far each computer is. Without it no computer has such a rest.
    pub fn with_slices(mut self, slices: Slices) -> Self {
        self.slices = Some(slices);
        self
    }
    pub fn slices(&self) -> Slices {
        self.slices.clone().unwrap_or_default()
    }
    /// Only who rests for itself is told apart.
    pub(super) fn asked_by(&mut self, computer: Uuid) {
        self.asks = self.slices.as_ref().map(|_| computer);
    }
    /// The end of the rest of the computer that asks now.
    pub(super) fn rests_until(&self, now: i64) -> Option<i64> {
        self.slices.as_ref()?.get(&self.asks?)?.rests_until(now)
    }
    /// The computer that asks now may open a post.
    pub(super) fn slice_on(&mut self, now: i64) {
        let (Some(slices), Some(computer)) = (&mut self.slices, self.asks) else {
            return;
        };
        let slice = slices.entry(computer).or_default();
        if slice.until.is_some() || now - slice.last >= RESTED {
            *slice = Slice {
                rested: slice.rested,
                ..Slice::default()
            };
        }
        slice.opened += 1;
        slice.last = now;
        if slice.opened >= AT_A_TIME {
            slice.until = Some(now + rest_of(computer, now));
            slice.rested = Some(now);
        }
    }
    /// Forget who rested long ago, and move with a clock that was set back.
    pub(super) fn move_slices(&mut self, now: i64, back: i64) {
        let Some(slices) = &mut self.slices else {
            return;
        };
        for slice in slices.values_mut() {
            slice.last -= back;
            slice.until = slice.until.map(|until| until - back);
            slice.rested = slice.rested.map(|rested| rested - back);
        }
        slices.retain(|_, slice| {
            slice.rested = slice.rested.filter(|rested| now - rested < REMEMBERED);
            let counts = match slice.until {
                Some(until) => until > now,
                None => now - slice.last < RESTED,
            };
            counts || slice.rested.is_some()
        });
    }
}
/// Another time after each slice, so that the computers do not go on together.
fn rest_of(computer: Uuid, now: i64) -> i64 {
    let mut digest = Sha256::new();
    digest.update(computer.as_bytes());
    digest.update(now.to_be_bytes());
    let digest: [u8; 32] = digest.finalize().into();
    let number = u64::from_be_bytes(std::array::from_fn(|at| digest[at]));
    let (least, most) = LONG_REST;
    least + (number % (most - least + 1) as u64) as i64
}
