//! What the owner chooses for every computer: which photos, how fast and at which hours.
use crate::base::hours::{BY_DAY, Hours, LONGEST_DAY_FREE, LONGEST_FREE, Window};
use crate::contracts::Timestamp;
use crate::contracts::pace::{Limited, Lowered, Speed, Used};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Which photos new work saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PhotoChoice {
    /// Also those of which it is not sure that somebody is in them.
    AnyTrace,
    /// Only those with somebody in them for sure.
    Person,
}

/// `GET /api/v1/photo-choice`, and the answer to a change of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoChoiceState {
    pub choice: PhotoChoice,
    /// The line that the owner drew: a photo is saved from this score on with `any_trace`.
    pub any_trace_from: f64,
    pub person_from: f64,
}

/// `PUT /api/v1/photo-choice`. It holds for every computer from the next work on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhotoChoiceChange {
    pub choice: PhotoChoice,
    /// Another line for `any_trace`. Without it the line stays where the owner left it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub any_trace_from: Option<f64>,
}
/// `POST /web/v1/photo-choice`, as the administrator asks it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangePhotoChoice {
    pub request_id: Uuid,
    pub change: PhotoChoiceChange,
}
impl PhotoChoiceChange {
    /// Whether the line lies where the detector can tell photos apart.
    pub fn validate(&self, person_from: f64) -> crate::Result<()> {
        let fits = match (self.choice, self.any_trace_from) {
            (_, None) => true,
            // Apps keep the scores of photos in thousandths, so a finer line would not be true.
            (PhotoChoice::AnyTrace, Some(from)) => {
                (LOWEST_LINE..person_from).contains(&from)
                    && (from * 1000.0).round() / 1000.0 == from
            }
            (PhotoChoice::Person, Some(_)) => false,
        };
        fits.then_some(())
            .ok_or_else(|| crate::Error::invalid("The line for saved photos is out of range."))
    }
}

/// One of the speeds that the owner can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpeedOffer {
    pub speed: Speed,
    /// About how long 100 posts take.
    pub minutes_for_100_posts: u32,
    pub posts_a_day: i64,
}
/// `GET /api/v1/speed`, and the answer to a change of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpeedState {
    pub speed: Speed,
    pub offers: Vec<SpeedOffer>,
    pub hours: HoursState,
    /// What was opened on Instagram in the last 24 hours, if anything. Servers up to build 203
    /// told it for each login.
    pub used: Vec<Used>,
    /// Only while the limits are lower than the chosen speed has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowered: Option<Lowered>,
    /// When the next post may be opened, if not now. A list may be read before that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts_from: Option<Timestamp>,
    /// The limit that `posts_from` stands for. None for the limits of an hour and of three.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts_limit: Option<Limited>,
    /// Only while all computers wait because Instagram refused one of them: until then no limit
    /// is the first reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_until: Option<Timestamp>,
    /// What fills the limit of a day now. Servers up to build 203 do not tell it, and know no
    /// [`SpeedChange::count`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted: Option<Counted>,
    /// Only in developer mode. The day, and hours that are not the whole day, are told as set aside
    /// then, so that an app of before goes on, too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developing: Option<DevelopingState>,
}
/// For a short time only the night, the limit of an hour and the waits after a 429 hold. The next 429
/// ends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DevelopingState {
    pub until: Timestamp,
    /// For all computers together. Fewer while Instagram is asked more gently.
    pub posts_an_hour: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Counted {
    pub posts: i64,
    pub lists: i64,
    /// So many posts may be opened by the end of the hours that are open now.
    pub most_posts: i64,
    /// Only after the owner let the day begin anew, for 24 hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
}
/// The hours of the day in which is collected, in the time zone of the server: what the owner chose,
/// as far as it lies by day. Nothing is collected at night, so they are never `off` and never reach
/// into it. A server up to 0.01.01 tells the choice as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HoursState {
    /// Of the windows. A server from before 0.00.57 does not tell it: Asia/Seoul.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    pub on: bool,
    pub windows: Vec<Window>,
    /// Until then only the day counts, and not the windows. Left out where that is the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_until: Option<Timestamp>,
    /// Until then the posts of 24 hours are not limited. Every other limit stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_free_until: Option<Timestamp>,
    /// Only while nothing is collected because of the hours: when the computer that asks begins
    /// again, or the first of all where nobody in particular asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens_at: Option<Timestamp>,
    /// Only while the computer that asks waits for nothing but its own beginning of the day, so
    /// that [`BeginChange::Here`] lets it begin now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_begin: bool,
    /// The computers for which that holds, where nobody in particular asks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub begin_later: Vec<BeginsLater>,
}
/// A computer that did not begin its day yet and may begin it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BeginsLater {
    pub computer: Uuid,
    pub name: String,
    /// When it begins by itself.
    pub opens_at: Timestamp,
}
impl HoursState {
    pub fn new(hours: Hours, now: i64) -> Self {
        let time = |at| chrono::DateTime::from_timestamp(at, 0).map(Timestamp::from);
        let opens = Some(hours.opens(now)).filter(|at| *at > now);
        let can_begin = hours.can_begin(now);
        let day_free_until = hours
            .day_free_until
            .filter(|_| !hours.day_counts(now))
            .and_then(time);
        let windows = hours.counting_windows();
        let free_until = hours
            .free_until
            .filter(|at| *at > now && windows != [BY_DAY]);
        Self {
            zone: Some(hours.zone.name().into()),
            on: true,
            windows,
            free_until: free_until.and_then(time),
            day_free_until,
            opens_at: opens.and_then(time),
            can_begin,
            begin_later: Vec::new(),
        }
    }
}
/// `PUT /api/v1/speed`. It holds for every computer from its next step on Instagram. What is
/// left out stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpeedChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<Speed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<HoursChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free: Option<FreeChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<DayChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub begin_now: Option<BeginChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<CountChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slowdown: Option<SlowdownChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developing: Option<DevelopingChange>,
}
/// `POST /web/v1/speed`, as the administrator asks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeSpeed {
    pub request_id: Uuid,
    pub change: SpeedChange,
}
/// What was counted for the limit of a day. A wait after a 429 and a lowered limit stay, and so
/// do the limits of ten minutes and an hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CountChange {
    /// Begin at nothing now.
    Anew,
}
/// The lower limits that are left from an earlier 429. A wait after one stays, and the next 429
/// lowers them again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SlowdownChange {
    /// The full limits of the chosen speed hold again.
    Lift,
}
/// See [`DevelopingState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DevelopingChange {
    /// For two hours from now. Refused with the code `developing_waits` during a wait after a 429.
    Begin,
    End,
}
/// Leave the posts of 24 hours unlimited for a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DayChange {
    Until(Timestamp),
    /// They are limited again.
    End,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoursChange {
    /// Without them the whole day counts.
    pub on: bool,
    /// Left out, they stay as they are. What of them lies at night is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<Vec<Window>>,
}
/// Set the hours aside for a time. The limits of the pace stay, and the night stays closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FreeChange {
    /// Until the hours begin the next time.
    Once,
    Until(Timestamp),
    /// The hours count again.
    End,
}
/// Let one computer begin its day now, and not at its own time between 8 and 10 o'clock: today only.
/// The night, chosen hours, every rest and every limit stay. Where it waits for one of those too,
/// or has begun already, nothing changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BeginChange {
    /// The computer that asks.
    Here,
    Computer(Uuid),
}
impl BeginChange {
    /// Which one it is, if `asking` asks. On the pages of the server no computer does.
    pub fn of(self, asking: Option<Uuid>) -> crate::Result<Uuid> {
        match self {
            Self::Computer(computer) => Ok(computer),
            Self::Here => asking
                .ok_or_else(|| crate::Error::invalid("It is not said which computer is to begin.")),
        }
    }
}
impl SpeedChange {
    /// The hours after this change, or none when it does not touch them.
    pub fn hours_after(
        &self,
        before: Hours,
        now: i64,
        asking: Option<Uuid>,
    ) -> crate::Result<Option<Hours>> {
        let mut hours = before.clone();
        if let Some(HoursChange { on, windows }) = self.hours.clone() {
            hours.on = on;
            hours.windows = windows.unwrap_or(hours.windows);
            // Older screens and commands still send hours of the night, or none at all.
            hours = hours.checked()?.kept_to_the_day();
        }
        match &self.free {
            // Without a rest there is nothing to set aside, and nothing sets aside the night.
            Some(FreeChange::Once) => {
                let opens = hours.opens(now);
                if opens > now && hours.is_day(now) {
                    hours.free_until = Some(opens);
                }
            }
            Some(FreeChange::Until(until)) => {
                let until = until.utc().timestamp();
                if !(now + 1..=now + LONGEST_FREE).contains(&until) {
                    return Err(crate::Error::invalid(
                        "The hours can be set aside for at most two weeks from now.",
                    ));
                }
                hours.free_until = Some(until);
            }
            Some(FreeChange::End) => hours.free_until = None,
            None => {}
        }
        match &self.day {
            Some(DayChange::Until(until)) => {
                let until = until.utc().timestamp();
                if !(now + 1..=now + LONGEST_DAY_FREE).contains(&until) {
                    return Err(crate::Error::invalid(
                        "The posts of 24 hours can be unlimited for at most one day from now.",
                    ));
                }
                hours.day_free_until = Some(until);
            }
            Some(DayChange::End) => hours.day_free_until = None,
            None => {}
        }
        // Last, so that it is seen with the hours that count from now on.
        if let Some(begin) = self.begin_now {
            hours = hours.begun_now(begin.of(asking)?, now).unwrap_or(hours);
        }
        Ok((hours != before).then_some(hours))
    }
}

/// Below this score the detector sees nothing at all.
pub const LOWEST_LINE: f64 = 0.01;

/// `GET /api/v1/photos/sample?count=N`: photos of the library by which the owner can judge
/// a line. Up to a quarter of them are ones in which a person was doubtful.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoSample {
    pub photos: Vec<i64>,
}

/// `GET /api/v1/faces`: the photo that stands for each profile, the same on every computer. A
/// profile without a photo in the archive is not among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Faces {
    pub faces: Vec<Face>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Face {
    pub username: String,
    /// Its number on this server.
    pub photo: i64,
    /// What it is, wherever it lies. An app keeps its picture by this.
    pub sha256: String,
}

/// More pictures are asked for one after the other, so that no answer takes long.
pub const FACES_AT_ONCE: usize = 8;

/// `POST /api/v1/faces/pictures`: small pictures of these photos, at most [`FACES_AT_ONCE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FacesWanted {
    pub photos: Vec<i64>,
}
/// Those that can be shown, in the order in which they were asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FacePictures {
    pub pictures: Vec<FacePicture>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FacePicture {
    pub photo: i64,
    /// In Base64.
    pub jpeg: String,
}
