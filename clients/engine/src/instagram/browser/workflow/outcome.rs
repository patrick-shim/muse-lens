//! What becomes of a post, also of one that cannot be taken.
use super::*;

#[derive(Default)]
pub struct PostOutcome {
    pub uploaded: u64,
    pub reused: u64,
    pub videos: u64,
    pub deferred: bool,
    pub outside: bool,
    pub limited: bool,
    pub without_navigation: bool,
    pub acquisition_skipped: bool,
}
/// The slides of a post by what became of them, over every time the post is read again.
#[derive(Default)]
pub(super) struct Taken {
    pub uploaded: BTreeSet<String>,
    pub videos: BTreeSet<String>,
    pub reused: BTreeSet<String>,
}
impl Taken {
    /// The server had it, unless this very run brought it.
    pub(super) fn had(&mut self, stable_key: &str) {
        if !self.uploaded.contains(stable_key) && !self.videos.contains(stable_key) {
            self.reused.insert(stable_key.to_owned());
        }
    }
    pub(super) fn outcome(&self, rest: PostOutcome) -> PostOutcome {
        PostOutcome {
            uploaded: self.uploaded.len() as u64,
            reused: self.reused.len() as u64,
            videos: self.videos.len() as u64,
            ..rest
        }
    }
}
pub(super) fn resumed_outcome(
    resume: &PostResumeResponse,
    without_navigation: bool,
) -> PostOutcome {
    PostOutcome {
        reused: resume.slides.len() as u64,
        outside: resume.date_action.as_str() == "outside_window",
        limited: resume.date_action.as_str() == "deferred_limit",
        deferred: resume.date_action.as_str() == "deferred_error"
            && resume.acquisition_skipped != Some(true),
        acquisition_skipped: resume.acquisition_skipped == Some(true),
        without_navigation,
        ..Default::default()
    }
}
pub fn recoverable(error: &Error) -> Option<(&'static str, &'static str)> {
    match error.kind {
        Kind::Navigation | Kind::EmptyDocument => Some(("navigation", "navigation_failed")),
        Kind::Publication => Some(("publication", "publication_unavailable")),
        Kind::Media | Kind::PipeTimeout => Some(("carousel", "carousel_incomplete")),
        Kind::Validation if error.is_deferrable_carousel_history_conflict() => {
            Some(("carousel", "carousel_incomplete"))
        }
        // Its membership was verified in the list, so the server takes no other word about that.
        Kind::Validation if error.is_other_post() => Some(("navigation", "navigation_failed")),
        Kind::Download => Some(("download", "download_failed")),
        // Photos come from Instagram and not from the server. This one may be there again later.
        Kind::Transport | Kind::Service if error.is_photo_download() => {
            Some(("download", "download_failed"))
        }
        // Only this post waits. When the server refuses every photo, the run still stops soon.
        _ if error.is_refused_photo() => Some(("download", "download_failed")),
        _ if error.is_refused_post() => Some(("publication", "publication_unavailable")),
        Kind::Analysis => Some(("analysis", "analysis_failed")),
        _ => None,
    }
}
/// Only established post-local outcomes can become a remembered skip. Command
/// acknowledgement, network failures and a page that broke down remain retryable across Resume.
pub fn permanent_skip(error: &Error) -> Option<(&'static str, &'static str)> {
    if error.is_page_lost() {
        return None;
    }
    match error.kind {
        Kind::Navigation if error.is_confirmed_missing_profile_link() => recoverable(error),
        Kind::Publication | Kind::Media | Kind::Download => recoverable(error),
        // It would hold this job for ever. A later job takes the post once more.
        _ if error.is_photo_set_aside() => recoverable(error),
        Kind::Analysis if error.is_analysis_input_failure() => recoverable(error),
        Kind::Validation if error.is_deferrable_carousel_history_conflict() => recoverable(error),
        _ => None,
    }
}
pub fn skip_message(reason: &str) -> &'static str {
    match reason {
        "publication_unavailable" => "publication details could not be read",
        "media_unavailable" => "photo or video content was unavailable",
        "carousel_incomplete" => "the carousel could not be read reliably",
        "download_failed" => "the original photo was unavailable",
        "analysis_failed" => "the photo could not be analysed",
        "membership_unverified" => "the registered post could not be verified in this profile",
        "membership_unavailable" => "the registered post is unavailable",
        "navigation_failed" => "the post could not be opened",
        _ => "the post could not be acquired",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::error::LocalOperation;

    #[test]
    fn a_page_that_broke_down_leaves_the_post_for_later() {
        for kind in [Kind::Publication, Kind::Media, Kind::Download] {
            assert!(permanent_skip(&Error::new(kind)).is_some());
            let lost = Error::new(kind).with_page_lost();
            assert!(permanent_skip(&lost).is_none() && recoverable(&lost).is_some());
        }
    }

    #[test]
    fn a_photo_that_is_away_is_no_server_that_is_away() {
        for kind in [Kind::Transport, Kind::Service] {
            let photo = Error::new(kind).at_local_operation(LocalOperation::PhotoDownload);
            assert_eq!(recoverable(&photo), Some(("download", "download_failed")));
            assert!(permanent_skip(&photo).is_none());
            assert!(recoverable(&Error::new(kind)).is_none());
        }
    }

    #[test]
    fn a_refusal_of_one_post_only_leaves_that_post() {
        for operation in ["post.inspect", "post.resume"] {
            let refused = Error::http(409, "conflict".into()).at_operation(operation);
            assert_eq!(recoverable(&refused).unwrap().0, "publication");
            // A server that is in trouble says nothing about the post.
            let away = Error::http(503, "service_unavailable".into()).at_operation(operation);
            assert!(recoverable(&away).is_none());
        }
        let end = Error::http(409, "conflict".into()).at_operation("job.complete");
        assert!(recoverable(&end).is_none());
    }

    #[test]
    fn a_post_of_somebody_else_is_passed_over_and_the_rest_goes_on() {
        let other =
            Error::new(Kind::Validation).at_local_operation(LocalOperation::MediaObservation);
        let left = Some(("navigation", "navigation_failed"));
        assert_eq!((recoverable(&other), permanent_skip(&other)), (left, None));
        // What the server refuses, or another step, is no word about the post.
        for error in [
            Error::new(Kind::Validation),
            Error::http(422, "invalid_request".into())
                .at_local_operation(LocalOperation::MediaObservation),
        ] {
            assert!(recoverable(&error).is_none());
        }
    }
}
