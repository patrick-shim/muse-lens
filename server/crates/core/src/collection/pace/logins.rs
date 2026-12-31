//! The logins that were used in the last day, as the owner sees them.
use super::LoginPace;
use crate::contracts::{
    pace::{Lowered, Opened, Used},
    web::DevelopingState,
};

/// The logins that were used in the last day, as the owner sees them.
#[derive(Debug, Clone, Default)]
pub struct Logins {
    pub used: Vec<Used>,
    /// The lowest limit among them.
    pub lowered: Option<Lowered>,
    /// When the next post may be opened. Only for a single login, as it differs between them.
    pub posts_from: Option<i64>,
    pub counted: Counting,
    pub developing: Option<DevelopingState>,
}
/// What fills the limits of a day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counting {
    pub opened: Opened,
    /// The posts that may be opened by now, with the hours of the day so far.
    pub posts: i64,
    /// The owner let it begin anew here, within the last 24 hours.
    pub from: Option<i64>,
}
impl Logins {
    pub fn new(logins: impl IntoIterator<Item = LoginPace>, now: i64) -> Self {
        let logins: Vec<_> = logins.into_iter().collect();
        let counted = logins.first().map(|pace| pace.counting(now));
        let developing = logins.first().and_then(LoginPace::developing_state);
        let logins = logins.into_iter().filter_map(|pace| {
            let used = pace.used(now);
            (used.last_24_hours != Opened::default()).then_some((used, pace))
        });
        let (used, paces): (Vec<_>, Vec<_>) = logins.unzip();
        Self {
            used,
            counted: counted.unwrap_or_default(),
            developing,
            lowered: paces
                .iter()
                .filter_map(LoginPace::lowered)
                .min_by_key(|lowered| lowered.posts_a_day),
            posts_from: match &paces[..] {
                [pace] => pace.posts_from(now),
                _ => None,
            },
        }
    }
}
