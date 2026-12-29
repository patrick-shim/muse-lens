//! How fast the pages answer, and when that is a sign to go slower.
use super::*;

/// Signs: this many page loads, a median above this and above this many times the usual
/// one, or this many errors among them.
pub const SIGN_LOADS: usize = 10;
pub const SIGN_MILLISECONDS: u32 = 4_000;
pub const SIGN_TIMES_USUAL: u64 = 2;
pub const SIGN_ERRORS: usize = 3;
/// The usual load time counts from this many loads, over these seconds.
pub const USUAL_LOADS: usize = 50;
pub const USUAL_SECONDS: i64 = 7 * DAY;
/// How quickly pages load on one computer. The app keeps it, also after a restart, and
/// reports a sign to the server with [`Report::sign`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PageLoads {
    /// The [`Allowance::change`] since which `recent` counts.
    pub(super) change: i64,
    /// Milliseconds, or none for an error.
    pub(super) recent: VecDeque<Option<u32>>,
    pub(super) usual: VecDeque<(i64, u32)>,
}
impl PageLoads {
    /// Record a page that Instagram itself answered, `milliseconds` or with an error. A page
    /// without any answer is a lost network and a 429 has its own message, so neither
    /// belongs here. True is a sign to go slower.
    pub fn answered(&mut self, now: i64, change: i64, milliseconds: Option<u32>) -> bool {
        if change != self.change {
            self.change = change;
            self.recent.clear();
        }
        self.recent.push_back(milliseconds);
        if self.recent.len() > SIGN_LOADS {
            self.recent.pop_front();
        }
        // A clock that was set back must not keep loads of the future for ever.
        self.usual
            .retain(|(at, _)| (now - USUAL_SECONDS..=now).contains(at));
        self.usual.extend(milliseconds.map(|time| (now, time)));
        let errors = self.recent.iter().filter(|load| load.is_none()).count();
        errors >= SIGN_ERRORS || (self.recent.len() == SIGN_LOADS && self.slow())
    }
    pub(super) fn slow(&self) -> bool {
        let now = median(self.recent.iter().copied().flatten());
        let usual = if self.usual.len() < USUAL_LOADS {
            0
        } else {
            median(self.usual.iter().map(|(_, time)| *time))
        };
        now > u64::from(SIGN_MILLISECONDS) && now > usual * SIGN_TIMES_USUAL
    }
}
fn median(times: impl Iterator<Item = u32>) -> u64 {
    let mut times: Vec<_> = times.map(u64::from).collect();
    times.sort_unstable();
    match times.len() {
        0 => 0,
        n => (times[(n - 1) / 2] + times[n / 2]) / 2,
    }
}
