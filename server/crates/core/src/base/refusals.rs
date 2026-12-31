//! Why the server refuses a request of an app, and what the app does then. `REFUSALS.md` says
//! how each of them comes about. A new refusal needs its line there.
//!
//! Every installed app reads exactly the two fields `code` and `message` of a refusal and knows
//! only the codes of its time. The reason therefore goes beside them, in two headers, and the
//! answer with it, so that an app of today also knows what to do about a reason of tomorrow.
use crate::{ErrorKind, base::situations::Situation};

/// The header with the reason.
pub const REASON: &str = "x-muselens-reason";
/// The header with what the app does about it.
pub const ANSWER: &str = "x-muselens-answer";

macro_rules! words {
    ($(#[$about:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $word:literal,)+ }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $name { $($(#[$doc])* $variant,)+ }
        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant,)+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $word,)+ }
            }
            pub fn of(word: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|known| known.as_str() == word)
            }
        }
    };
}
words! {
    /// What an app does about a refusal. Only `NeedsOwner` and `UpdateApp` stop for a person.
    Answer {
        /// The same request again after a while. When that does not help, as `LookAgain`.
        AskAgain = "ask_again",
        /// Give the job back, get it anew and read what the server has of it. When the same
        /// comes back, as `PassProfile`.
        LookAgain = "look_again",
        /// Continue without this post, photo or note. A later run comes back to it.
        LeaveOut = "leave_out",
        /// Nothing of this run can go on. Let it go and begin a new one of the same profiles.
        /// What was stored stays, so nothing is brought twice.
        BeginAnew = "begin_anew",
        /// Continue with the next profile and say what this one lacks.
        PassProfile = "pass_profile",
        /// Only a newer app can do this.
        UpdateApp = "update_app",
        /// Only the owner can change what is in the way.
        NeedsOwner = "needs_owner",
        /// The owner stopped this work.
        Stop = "stop",
    }
}

macro_rules! refusals {
    ($($variant:ident = $reason:literal, $kind:ident $code:literal, $answer:ident;)+) => {
        words! {
            /// Every reason with which the server refuses a request of an app.
            Refusal { $($variant = $reason,)+ }
        }
        impl Refusal {
            pub fn answer(self) -> Answer {
                match self { $(Self::$variant => Answer::$answer,)+ }
            }
            pub fn kind(self) -> ErrorKind {
                match self { $(Self::$variant => ErrorKind::$kind,)+ }
            }
            /// What an app from before the reasons reads. It never changes.
            pub fn code(self) -> &'static str {
                match self { $(Self::$variant => $code,)+ }
            }
        }
    };
}
refusals! {
    // Any request.
    RequestInvalid = "request_invalid", Invalid "invalid_request", PassProfile;
    RequestTooLarge = "request_too_large", Invalid "request_body_too_large", PassProfile;
    RequestKeyless = "request_keyless", Invalid "missing_idempotency_key", UpdateApp;
    RequestKeyUnexpected = "request_key_unexpected", Invalid "unexpected_idempotency_key", UpdateApp;
    RequestKeyDiffers = "request_key_differs", Invalid "idempotency_mismatch", LeaveOut;
    RequestLengthInvalid = "request_length_invalid", Invalid "invalid_content_length", AskAgain;
    RequestSlow = "request_slow", Unavailable "request_timeout", AskAgain;
    AddressUnknown = "address_unknown", Invalid "invalid_host", NeedsOwner;
    RouteUnknown = "route_unknown", NotFound "route_not_found", NeedsOwner;
    MethodUnknown = "method_unknown", Invalid "method_not_allowed", NeedsOwner;
    AnswerDiffers = "answer_differs", Conflict "conflict", BeginAnew;
    RecordBroken = "record_broken", Conflict "conflict", PassProfile;
    ChangedMeanwhile = "changed_meanwhile", Conflict "conflict", LookAgain;

    // The computer.
    ComputerUnknown = "computer_unknown", Unauthorized "invalid_agent_credential", NeedsOwner;
    ConnectionEnded = "connection_ended", Conflict "connection_request_ended", NeedsOwner;
    ComputerNameTaken = "computer_name_taken", Conflict "computer_name_taken", LookAgain;
    ComputerAway = "computer_away", Conflict "computer_away", LookAgain;
    OrderNotNow = "order_not_now", Conflict "order_not_now", LookAgain;
    AppTooOld = "app_too_old", Conflict "client_update_required", UpdateApp;
    AppUnsupported = "app_unsupported", Conflict "conflict", UpdateApp;
    DetectorDiffers = "detector_differs", Invalid "invalid_request", UpdateApp;
    PackageUnknown = "package_unknown", NotFound "not_found", LookAgain;
    PackagePartUnknown = "package_part_unknown", Invalid "invalid_range", LookAgain;

    // The next job.
    ServerUpdating = "server_updating", Conflict "server_updating", AskAgain;
    PlacesTaken = "places_taken", Conflict "browser_busy", AskAgain;
    RunWaiting = "run_waiting", Conflict "campaign_waiting", AskAgain;
    ArchiveAway = "archive_away", Conflict "claim_archive_unavailable", AskAgain;
    ArchiveOff = "archive_off", Conflict "claim_archive_disabled", NeedsOwner;
    ArchiveUnclear = "archive_unclear", Conflict "conflict", NeedsOwner;
    JobSettling = "job_settling", Conflict "claim_processing", AskAgain;
    JobNotDue = "job_not_due", Conflict "claim_not_due", AskAgain;
    JobPaused = "job_paused", Conflict "claim_paused", NeedsOwner;
    ProfileOff = "profile_off", Conflict "claim_profile_unavailable", PassProfile;
    ProfileUnknown = "profile_unknown", NotFound "not_found", PassProfile;
    ProfileTaken = "profile_taken", Conflict "profile_already_queued", PassProfile;
    SetsFull = "sets_full", Conflict "sets_full", LookAgain;
    SetChanged = "set_changed", Conflict "set_changed", LookAgain;
    ComputerThere = "computer_there", Conflict "computer_there", LookAgain;
    DevelopingWaits = "developing_waits", Conflict "developing_waits", LookAgain;
    ProfileFolderless = "profile_folderless", Conflict "conflict", NeedsOwner;
    ProfilesMissing = "profiles_missing", Conflict "conflict", NeedsOwner;
    SettingsMissing = "settings_missing", Conflict "conflict", NeedsOwner;
    SettingsOld = "settings_old", Conflict "processing_upgrade_required", NeedsOwner;
    BrowserDiffers = "browser_differs", Conflict "conflict", BeginAnew;
    RunOfAnother = "run_of_another", Conflict "conflict", BeginAnew;
    RunUnknown = "run_unknown", NotFound "not_found", BeginAnew;
    RunOver = "run_over", Conflict "conflict", BeginAnew;
    JobOld = "job_old", Conflict "processing_upgrade_required", BeginAnew;
    JobUnknown = "job_unknown", NotFound "not_found", BeginAnew;
    JobOver = "job_over", Conflict "conflict", BeginAnew;
    JobInUse = "job_in_use", Conflict "conflict", AskAgain;
    JobUnsettled = "job_unsettled", Conflict "conflict", BeginAnew;
    JobDiffers = "job_differs", Conflict "conflict", BeginAnew;
    ModelUnapproved = "model_unapproved", Conflict "conflict", UpdateApp;

    // The right to work on a job.
    LeaseLost = "lease_lost", Conflict "lease_lost", LookAgain;
    LeaseExpired = "lease_expired", Conflict "expired_lease", LookAgain;
    LeaseRenewed = "lease_renewed", Conflict "stale_fence", LookAgain;
    LeaseTokenOld = "lease_token_old", Conflict "stale_lease", LookAgain;
    LeaseOfAnother = "lease_of_another", Conflict "wrong_lease_owner", LookAgain;
    JobCancelled = "job_cancelled", Conflict "cancelled_job", Stop;

    // The list of a profile.
    ListClosed = "list_closed", Conflict "conflict", LookAgain;
    ListKindDiffers = "list_kind_differs", Conflict "conflict", LookAgain;
    ListCheckpointDiffers = "list_checkpoint_differs", Conflict "conflict", LookAgain;
    ListOutOfOrder = "list_out_of_order", Conflict "conflict", LookAgain;
    ListUnfinished = "list_unfinished", Conflict "conflict", LookAgain;
    ListChanged = "list_changed", Conflict "conflict", LookAgain;
    ListLimited = "list_limited", Conflict "conflict", NeedsOwner;
    ListMissing = "list_missing", Conflict "conflict", LookAgain;
    SkipsNotAgreed = "skips_not_agreed", Conflict "conflict", LookAgain;

    // A post.
    PostUnlisted = "post_unlisted", NotFound "not_found", LeaveOut;
    PostClosed = "post_closed", Conflict "conflict", LeaveOut;
    PostSkipped = "post_skipped", Conflict "post_skipped", LeaveOut;
    PostSettling = "post_settling", Conflict "acquisition_skip_pending", LeaveOut;
    PostDateDiffers = "post_date_differs", Conflict "conflict", LeaveOut;
    SlidesDiffer = "slides_differ", Conflict "conflict", LeaveOut;
    SlidesTooMany = "slides_too_many", Conflict "conflict", LeaveOut;
    SlidesUnfinished = "slides_unfinished", Conflict "conflict", LeaveOut;
    PostsUnfinished = "posts_unfinished", Conflict "conflict", LookAgain;

    // A photo.
    PhotoUnknown = "photo_unknown", NotFound "not_found", LeaveOut;
    PhotoInvalidNumber = "photo_invalid_number", Invalid "invalid_asset_identity", LeaveOut;
    PhotoTooLarge = "photo_too_large", Conflict "conflict", LeaveOut;
    PhotoKindRefused = "photo_kind_refused", Conflict "conflict", LeaveOut;
    PhotoBytesDiffer = "photo_bytes_differ", Conflict "conflict", LeaveOut;
    PhotoSettling = "photo_settling", Conflict "upload_recovery_pending", LeaveOut;
    PhotoSetAside = "photo_set_aside", Conflict "conflict", LeaveOut;
    ReportDiffers = "report_differs", Conflict "conflict", LeaveOut;
    ReportUnsure = "report_unsure", Conflict "conflict", LeaveOut;
    UploadClosed = "upload_closed", Conflict "conflict", LeaveOut;
    UploadCut = "upload_cut", Conflict "conflict", LeaveOut;

    // A note for the log.
    NoteOutOfOrder = "note_out_of_order", Conflict "conflict", LeaveOut;
}
impl Refusal {
    /// The app only came a little too early. It asks again by itself, and nothing is wrong.
    pub fn passes_by_itself(self) -> bool {
        use Refusal::*;
        matches!(
            self,
            ServerUpdating
                | PlacesTaken
                | RunWaiting
                | JobSettling
                | JobNotDue
                | JobInUse
                | PostSettling
        )
    }
    /// What a code alone says. Several reasons share the general ones, which say too little.
    pub(crate) fn of_code(code: &str) -> Option<Self> {
        match code {
            "conflict" | "not_found" => None,
            "invalid_request" => Some(Self::RequestInvalid),
            "processing_upgrade_required" => Some(Self::SettingsOld),
            code => Self::ALL.iter().copied().find(|known| known.code() == code),
        }
    }
}

impl Refusal {
    /// What the owner reads where only they can go on: exactly for `NeedsOwner` and `UpdateApp`.
    /// Nothing of these is a matter of Instagram.
    pub fn situation(self) -> Option<Situation> {
        Some(match self {
            Self::AddressUnknown => Situation::ServerMoved,
            Self::RouteUnknown | Self::MethodUnknown => Situation::ServerTooOld,
            Self::ComputerUnknown => Situation::ConnectionRefused,
            Self::ConnectionEnded => Situation::ConnectionExpired,
            Self::ArchiveOff => Situation::StorageOff,
            Self::ArchiveUnclear => Situation::StorageUnclear,
            Self::JobPaused => Situation::ServerPaused,
            Self::ProfileFolderless => Situation::NoFolder,
            Self::ProfilesMissing => Situation::NoProfiles,
            Self::SettingsMissing | Self::SettingsOld => Situation::ServerSettings,
            Self::ListLimited => Situation::ListLimited,
            _ => match self.answer() {
                Answer::UpdateApp => Situation::UpdateRequired,
                _ => return None,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_is_written_down_with_what_the_app_does() {
        let written = include_str!("../../../../REFUSALS.md");
        for refusal in Refusal::ALL {
            let line = format!(
                "| `{}` | `{}` |",
                refusal.as_str(),
                refusal.answer().as_str()
            );
            assert_eq!(
                written.matches(&line).count(),
                1,
                "REFUSALS.md lacks {line}"
            );
        }
        for answer in Answer::ALL {
            assert!(written.contains(&format!("- **`{}`**", answer.as_str())));
        }
        let lines = written
            .lines()
            .filter(|line| line.starts_with("| `"))
            .count();
        assert_eq!(
            lines,
            Refusal::ALL.len(),
            "REFUSALS.md names a reason that is gone"
        );
    }

    #[test]
    fn reasons_are_words_that_a_header_carries_and_no_two_are_the_same() {
        let reasons: std::collections::BTreeSet<_> = Refusal::ALL
            .iter()
            .map(|refusal| refusal.as_str())
            .collect();
        assert_eq!(reasons.len(), Refusal::ALL.len());
        assert!(reasons.iter().all(|word| {
            word.bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        }));
        assert_eq!(Refusal::of("post_closed"), Some(Refusal::PostClosed));
        assert_eq!(Refusal::of("a_reason_of_tomorrow"), None);
    }

    #[test]
    fn the_owner_is_told_exactly_where_only_they_can_go_on() {
        for refusal in Refusal::ALL {
            let theirs = matches!(refusal.answer(), Answer::NeedsOwner | Answer::UpdateApp);
            let words = refusal.situation().map(Situation::words);
            assert_eq!(words.is_some(), theirs, "{refusal:?}");
            if let Some(words) = words {
                assert!(
                    words.you_can.is_some(),
                    "{refusal:?} does not say what to do"
                );
                assert_ne!(refusal.situation(), Some(Situation::Problem));
            }
        }
    }

    #[test]
    fn nobody_is_needed_for_what_passes_by_itself() {
        let calm = [Answer::AskAgain, Answer::LeaveOut];
        for refusal in Refusal::ALL.iter().filter(|one| one.passes_by_itself()) {
            assert!(calm.contains(&refusal.answer()), "{}", refusal.as_str());
        }
    }
}
