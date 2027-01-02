//! What the screens under `/web/v1` read and change, and how a job's facts become the
//! words a screen shows.
use crate::{
    Result,
    captions::training::Outcome,
    contracts::captions::{CaptionClaimWish, CaptionEnd, CaptionOffer},
    contracts::maintenance::{Maintenance, Standstill},
    contracts::web::{
        CaptionCounts, ComputersNow, Faces, LargerPhotos, PhotoChoiceChange, PhotoChoiceState,
        PhotoSample, Profile, ProfilePage, ProfilePriority, ProfileState, ProfileWork, Progress,
        ServerHealth, SkippedPage, SpeedChange, SpeedState, WaitReason,
    },
    photos::media::ByteIdentity,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// Text in its composed Unicode form, for comparing what was typed with what is stored.
pub fn composed(value: &str) -> String {
    unicode_normalization::UnicodeNormalization::nfc(value).collect()
}

/// The facts about one unfinished job that decide what it is waiting for.
#[derive(Debug, Clone, Default)]
pub struct JobFacts {
    pub state: String,
    /// A run holds it and its lease has not ended.
    pub run_alive: bool,
    pub not_before: Option<DateTime<Utc>>,
    pub last_error_type: Option<String>,
    pub profile_on: bool,
    pub archive_usable: bool,
}

/// `None`: a computer is collecting. Otherwise why not, and until when if that is known.
pub fn waiting(
    facts: &JobFacts,
    now: DateTime<Utc>,
) -> Option<(WaitReason, Option<DateTime<Utc>>)> {
    match facts.state.as_str() {
        "leased" | "running" if facts.run_alive => return None,
        "leased" | "running" => return Some((WaitReason::ComputerNotAnswering, None)),
        "processing" => return Some((WaitReason::Saving, None)),
        _ => {}
    }
    let due = facts
        .not_before
        .filter(|at| facts.state == "queued" && *at > now);
    // The error types are the names the apps send with a failed job.
    let reason = match facts.last_error_type.as_deref() {
        _ if !facts.profile_on => WaitReason::ProfileOff,
        _ if !facts.archive_usable => WaitReason::ArchiveUnavailable,
        // Once a queued job's retry time has passed, the 429 no longer holds it.
        Some("RateLimited") if facts.state != "queued" || due.is_some() => {
            return Some((WaitReason::RateLimited, due));
        }
        Some("Login" | "Authentication") => WaitReason::SignedOut,
        Some("Restriction") => WaitReason::Restricted,
        _ if facts.state == "paused" => WaitReason::Paused,
        _ if due.is_some() => return Some((WaitReason::Scheduled, due)),
        _ => WaitReason::WaitingForComputer,
    };
    Some((reason, None))
}

/// Whose right to change profiles is checked together with the change.
#[derive(Debug, Clone, Copy)]
pub enum Caller<'a> {
    /// The token of an administrator session.
    Session(&'a str),
    /// A connected computer.
    App(Uuid),
}

/// Who changes a profile and which request it is, so that a repeated request gets the
/// same answer.
#[derive(Debug, Clone, Copy)]
pub struct Change<'a> {
    pub caller: Caller<'a>,
    pub actor: &'a str,
    pub request_id: Uuid,
}

/// The answer to a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeOutcome {
    Done(Box<Profile>),
    /// The version the page showed is not the present one.
    Changed(Box<Profile>),
}

#[derive(Debug, Clone, Default)]
pub struct ProfileFilter {
    pub search: String,
    /// `None`: on and paused.
    pub state: Option<ProfileState>,
    pub cursor: Option<String>,
}

/// A photo that the archive should hold, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPhoto {
    pub identity: ByteIdentity,
    /// Folder and file name of every copy.
    pub places: Vec<(String, String)>,
}

/// What the connected apps show and set for the whole library.
#[async_trait]
pub trait LibraryOverview: Send + Sync {
    /// What every connected computer does. `asking` is one of them.
    async fn computers(&self, asking: Uuid) -> Result<ComputersNow>;
    async fn caption_counts(&self) -> Result<CaptionCounts>;
    async fn photo_choice(&self) -> Result<PhotoChoiceState>;
    /// For work that begins later. Work that has begun keeps its choice.
    async fn choose_photos(
        &self,
        change: &PhotoChoiceChange,
        actor: &str,
    ) -> Result<PhotoChoiceState>;
    /// With the hours of this computer, which begins each day at a time of its own.
    async fn speed(&self, computer: Option<Uuid>) -> Result<SpeedState>;
    /// From the next step of every computer on.
    async fn change_speed(
        &self,
        change: &SpeedChange,
        actor: &str,
        computer: Option<Uuid>,
    ) -> Result<SpeedState>;
    /// Photos of `archive` in no order, that `kept_photo` finds. Both are refused as
    /// unavailable while the archive is away.
    async fn photo_sample(&self, archive: Uuid, count: u16) -> Result<PhotoSample>;
    async fn kept_photo(&self, archive: Uuid, photo: i64) -> Result<Option<KeptPhoto>>;
    /// One photo of `archive` for each profile, that `kept_photo` finds.
    async fn faces(&self, archive: Uuid) -> Result<Faces>;
}

/// The owner's word that all work stands still. Every part of the server keeps to it.
#[async_trait]
pub trait MaintenanceDesk: Send + Sync {
    /// `None`: the work goes on.
    async fn standstill(&self) -> Result<Option<Standstill>>;
    async fn maintenance(&self) -> Result<Maintenance>;
    async fn stop(&self, actor: &str) -> Result<()>;
    /// The work begins when the archive proved that it can be written.
    async fn start(&self, actor: &str) -> Result<()>;
}

/// The photos that wait for a caption, for the computers that write one.
#[async_trait]
pub trait CaptionWork: Send + Sync {
    /// Photos of `archive` with numbers below `before`, newest first. `asked`: only
    /// those that the owner asked for.
    async fn waiting(
        &self,
        computer: Uuid,
        archive: Uuid,
        before: i64,
        asked: bool,
    ) -> Result<Vec<CaptionOffer>>;
    /// The ticket of the claim, or `None` when another computer has the photo or it gets no
    /// caption any more.
    async fn claim(
        &self,
        computer: Uuid,
        photo: i64,
        writer: &CaptionClaimWish,
    ) -> Result<Option<Uuid>>;
    /// Ends the claim, also when nothing of the outcome may be kept. It can be said again
    /// when the answer was lost.
    async fn finish(
        &self,
        computer: Uuid,
        photo: i64,
        ticket: Uuid,
        outcome: &Outcome,
    ) -> Result<CaptionEnd>;
}

#[async_trait]
pub trait ProfileDirectory: Send + Sync {
    async fn page(&self, filter: &ProfileFilter) -> Result<ProfilePage>;
    async fn create(
        &self,
        change: Change<'_>,
        username: &str,
        folder: &str,
    ) -> Result<ChangeOutcome>;
    async fn update(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        username: &str,
        folder: &str,
    ) -> Result<ChangeOutcome>;
    async fn set_on(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        on: bool,
    ) -> Result<ChangeOutcome>;
    /// Out of the list and out of every new run. Photos, history and stopped work stay.
    async fn archive(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome>;
    /// Back into the list, and on.
    async fn restore(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome>;
    async fn prioritize(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        priority: ProfilePriority,
    ) -> Result<ChangeOutcome>;
    /// The posts that a collection skipped or whose photos are gone.
    async fn skipped(&self, id: i64, cursor: Option<&str>) -> Result<SkippedPage>;
    /// Counts their tries from now on. No `posts`: all that may be opened.
    async fn ask_again(
        &self,
        change: Change<'_>,
        id: i64,
        posts: &[String],
    ) -> Result<ChangeOutcome>;
    /// The next collections open these posts, or all, and take what is wider there than here.
    async fn want_larger(
        &self,
        change: Change<'_>,
        id: i64,
        posts: &[String],
        photos: &LargerPhotos,
    ) -> Result<ChangeOutcome>;
    /// The next collection saves this photo, whatever the person check says.
    async fn want_photo(
        &self,
        change: Change<'_>,
        id: i64,
        post: &str,
        slide: u32,
    ) -> Result<ChangeOutcome>;
}

/// The work of a profile, from the facts of its unfinished job.
pub fn profile_work(facts: &JobFacts, computer: Option<String>, now: DateTime<Utc>) -> ProfileWork {
    let waiting = waiting(facts, now);
    ProfileWork {
        waiting: waiting.map(|(reason, _)| reason),
        until: waiting.and_then(|(_, until)| until).map(Into::into),
        computer,
        post: None,
        posts: None,
        photos_saved: None,
    }
}

/// Fingerprints of what a page shows. A difference between two of them is an event.
pub type Watermarks = std::collections::BTreeMap<(WatchKind, String), String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WatchKind {
    Profile,
    Progress,
}

/// The state of the server itself.
#[async_trait]
pub trait HealthReader: Send + Sync {
    async fn health(&self) -> Result<ServerHealth>;
}

#[async_trait]
pub trait ProgressReader: Send + Sync {
    async fn progress(&self) -> Result<Progress>;
    async fn watermarks(&self) -> Result<Watermarks>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        "2026-12-27T00:00:00Z".parse().expect("time")
    }
    fn facts(state: &str) -> JobFacts {
        JobFacts {
            state: state.into(),
            profile_on: true,
            archive_usable: true,
            ..JobFacts::default()
        }
    }

    #[test]
    fn a_job_says_why_it_is_not_running() {
        use WaitReason as R;
        let later = now() + chrono::Duration::hours(8);
        let earlier = now() - chrono::Duration::hours(1);
        let with = |state: &str, change: fn(&mut JobFacts)| {
            let mut f = facts(state);
            change(&mut f);
            f
        };
        let table: Vec<(JobFacts, Option<R>)> = vec![
            (with("running", |f| f.run_alive = true), None),
            (with("leased", |f| f.run_alive = true), None),
            (facts("running"), Some(R::ComputerNotAnswering)),
            (facts("leased"), Some(R::ComputerNotAnswering)),
            (facts("processing"), Some(R::Saving)),
            (facts("paused"), Some(R::Paused)),
            (
                with("paused", |f| f.last_error_type = Some("RateLimited".into())),
                Some(R::RateLimited),
            ),
            // Its retry time has passed, so nothing holds it back.
            (
                with("queued", |f| f.last_error_type = Some("RateLimited".into())),
                Some(R::WaitingForComputer),
            ),
            (
                with("queued", |f| f.last_error_type = Some("Login".into())),
                Some(R::SignedOut),
            ),
            (
                with("paused", |f| f.last_error_type = Some("Restriction".into())),
                Some(R::Restricted),
            ),
            (
                with("queued", |f| f.profile_on = false),
                Some(R::ProfileOff),
            ),
            (
                with("queued", |f| f.archive_usable = false),
                Some(R::ArchiveUnavailable),
            ),
            (facts("queued"), Some(R::WaitingForComputer)),
            (
                with("queued", |f| {
                    f.last_error_type = Some("LeaseExpired".into())
                }),
                Some(R::WaitingForComputer),
            ),
        ];
        for (facts, expected) in table {
            assert_eq!(waiting(&facts, now()).map(|w| w.0), expected, "{facts:?}");
        }
        let mut due = facts("queued");
        due.not_before = Some(later);
        assert_eq!(waiting(&due, now()), Some((R::Scheduled, Some(later))));
        due.not_before = Some(earlier);
        assert_eq!(waiting(&due, now()), Some((R::WaitingForComputer, None)));
        // A 429 wait keeps its reason and says when it ends.
        due.not_before = Some(later);
        due.last_error_type = Some("RateLimited".into());
        assert_eq!(waiting(&due, now()), Some((R::RateLimited, Some(later))));
    }
}
