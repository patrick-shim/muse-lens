//! Replaceable server capabilities and immutable transport-independent operation objects.
//! Implementations own each mutation transaction and preserve exact replay bodies.
mod administration;
mod archives;
mod computers;
mod jobs;
mod posts;
mod profiles;
pub use administration::*;
pub use archives::*;
pub use computers::*;
pub use jobs::*;
pub use posts::*;
pub use profiles::*;

use serde_json::Value;

pub struct ReplayResponse {
    pub body: Value,
    pub status: u16,
}
pub enum MutationReply<T> {
    Fresh(T),
    Replayed(ReplayResponse),
}
