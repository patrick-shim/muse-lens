//! What this computer keeps of the pace, on its disk and while it runs.
use super::*;

/// A time that is over as soon as one of two clocks says so. The first one cannot be set
/// but may stand still while the computer sleeps. The second one is the opposite.
#[derive(Clone, Copy)]
pub(crate) struct Until {
    steady: Instant,
    wall: DateTime<Utc>,
}
impl Until {
    pub(super) fn since(sent: Sent, seconds: i64) -> Self {
        let time = Duration::from_secs(seconds.max(0) as u64);
        Self {
            steady: sent.0 + time,
            wall: sent.1 + time,
        }
    }
    pub(super) fn left(self) -> Duration {
        self.steady.saturating_duration_since(Instant::now()).min(
            (self.wall - crate::waiting::wake::now())
                .to_std()
                .unwrap_or_default(),
        )
    }
    pub(crate) fn over(self) -> bool {
        self.left().is_zero()
    }
}
/// A 429 that the server does not know yet. Nothing is asked before it does.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SlowDown {
    pub(super) key: Uuid,
    /// None while this computer has to ask for the last one first.
    pub(super) round: Option<i64>,
    pub(super) retry_after_at_ms: Option<u64>,
    pub(super) progress: bool,
}
/// Kept for each login that was used here.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    /// When the server last answered about this login. Another computer may have met a 429
    /// after that.
    pub(super) answered_at_ms: u64,
    pub(super) round: i64,
    pub(super) change: i64,
    pub(super) loads: PageLoads,
    /// Not reported yet, like the two after it.
    pub(super) by_hand: u64,
    pub(super) requests: u64,
    pub(super) sign: Option<i64>,
    /// A post was finished since the round.
    pub(super) progress: bool,
    pub(super) slow_down: Option<SlowDown>,
    /// The last one that the server knows: its round and the time that Instagram named.
    pub(super) told: Option<(i64, u64)>,
    /// The owner saw that nothing continues by itself since this round.
    pub(super) stopped_shown: Option<i64>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stored {
    pub(super) version: u8,
    /// The totals of the app that are already counted.
    pub(super) session: Option<Uuid>,
    pub(super) requests: u64,
    pub(super) by_hand: u64,
    /// The last 429 that is already reported.
    pub(super) slow_down_at_ms: u64,
    /// Whose run was the last one. Only this login may continue by itself. Versions before
    /// 0.00.91 forgot it with each permit.
    pub(super) held: Option<String>,
    pub(super) logins: BTreeMap<String, Login>,
}
/// The signed-in account now.
#[derive(Clone)]
pub(super) struct Current {
    pub(super) number: String,
    pub(super) mark: String,
}
#[derive(Clone, Copy)]
pub(super) struct Live {
    pub(super) factor: i64,
    pub(super) rest: Option<Until>,
}
pub(super) fn now_ms() -> u64 {
    Utc::now().timestamp_millis().max(0) as u64
}
pub(super) fn load(path: &std::path::Path) -> Result<Stored> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Stored {
            version: 1,
            ..Stored::default()
        }),
        Err(_) => Err(Error::new(Kind::Bootstrap)),
        Ok(_) => {
            let bytes = bootstrap::read_regular(path, MOST_STORED, true)?;
            let stored: Stored =
                serde_json::from_slice(&bytes).map_err(crate::base::error::filesystem)?;
            if stored.version != 1 {
                return Err(Error::new(Kind::Bootstrap));
            }
            Ok(stored)
        }
    }
}
