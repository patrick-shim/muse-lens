//! Why a post is not on the NAS with all of its photos, and when it is tried again.
use super::{Line, Tone};
use crate::base::reasons::NextTry;
use muselens_language::phrase;

news! {
    /// Why the last try failed, by the names of `PostDeferRequestReason`.
    Skip {
        Navigation "navigation_failed" Warn "The post did not open";
        Publication "publication_unavailable" Warn "The post was deleted or cannot be seen";
        Media "media_unavailable" Warn "No photo was found";
        Carousel "carousel_incomplete" Warn "Some of several photos could not be reached";
        Download "download_failed" Warn "The photo could not be downloaded";
        Analysis "analysis_failed" Warn "Could not check whether a person is shown";
        Ownership "ownership_unverified" Warn "The post is by somebody else";
        Membership "membership_unverified" Warn "Could not confirm that the post belongs to this profile";
        Unseen "membership_unavailable" Warn "Could not see whether the post belongs to this profile";
        // The server says these itself, of a post that was opened again and taken completely.
        NoPerson "no_person" Ok "No person was seen in the missing photos, so they were not saved";
        NothingMore "nothing_more" Ok "The post has no more photos to save";
    }
}

/// The words for the name of a reason. A newer server may know more of them.
pub fn skip(reason: &str) -> &'static str {
    Skip::ALL
        .iter()
        .find(|each| each.name() == reason)
        .map_or_else(|| phrase("Could not be read"), |each| each.line().text)
}

pub const NEXT_TRIES: [NextTry; 5] = [
    NextTry::NextRun,
    NextTry::Later,
    NextTry::OnRequest,
    NextTry::OutsideDates,
    NextTry::Never,
];

pub fn next_try(next: NextTry) -> &'static str {
    phrase(match next {
        NextTry::NextRun => "It is collected again next time",
        NextTry::Later => "It rests after several failures within a month",
        NextTry::OnRequest => "Press Collect again to get it",
        NextTry::OutsideDates => "The post is outside the chosen dates",
        NextTry::Never => "It is not collected again",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::discovery::PostDeferRequestReason;

    #[test]
    fn every_reason_that_the_engine_can_give_has_words() {
        for each in Skip::ALL
            .iter()
            .filter(|each| !matches!(each, Skip::NoPerson | Skip::NothingMore))
        {
            serde_json::from_value::<PostDeferRequestReason>(each.name().into()).unwrap();
        }
        assert_eq!(skip("of_a_newer_server"), "읽지 못했습니다");
        assert_eq!(skip("download_failed"), "사진을 내려받지 못했습니다");
    }
}
