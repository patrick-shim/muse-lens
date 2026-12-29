//! Why a post is not on the NAS with all of its photos, and when it is tried again.
use super::{Line, Tone};
use crate::contracts::web::NextTry;

news! {
    /// Why the last try failed, by the names of `PostDeferRequestReason`.
    Skip {
        Navigation "navigation_failed" Warn "포스트가 열리지 않았습니다";
        Publication "publication_unavailable" Warn "지워졌거나 볼 수 없는 포스트입니다";
        Media "media_unavailable" Warn "사진을 찾지 못했습니다";
        Carousel "carousel_incomplete" Warn "여러 장 중 일부를 넘겨 보지 못했습니다";
        Download "download_failed" Warn "사진을 내려받지 못했습니다";
        Analysis "analysis_failed" Warn "사람이 있는지 확인하지 못했습니다";
        Ownership "ownership_unverified" Warn "다른 사람이 올린 포스트입니다";
        Membership "membership_unverified" Warn "이 프로필의 포스트인지 확인하지 못했습니다";
        Unseen "membership_unavailable" Warn "이 프로필의 포스트인지 볼 수 없었습니다";
    }
}

/// The words for the name of a reason. A newer server may know more of them.
pub fn skip(reason: &str) -> &'static str {
    Skip::ALL
        .iter()
        .find(|each| each.name() == reason)
        .map_or("읽지 못했습니다", |each| each.line().text)
}

pub const NEXT_TRIES: [NextTry; 5] = [
    NextTry::NextRun,
    NextTry::Later,
    NextTry::OnRequest,
    NextTry::OutsideDates,
    NextTry::Never,
];

pub fn next_try(next: NextTry) -> &'static str {
    match next {
        NextTry::NextRun => "다음 수집 때 다시 받습니다",
        NextTry::Later => "한 달 안에 여러 번 실패해 쉬고 있습니다",
        NextTry::OnRequest => "다시 받기를 누르면 받습니다",
        NextTry::OutsideDates => "수집할 기간 밖의 포스트입니다",
        NextTry::Never => "다시 받지 않습니다",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::discovery::PostDeferRequestReason;

    #[test]
    fn every_reason_that_the_engine_can_give_has_words() {
        for each in Skip::ALL {
            serde_json::from_value::<PostDeferRequestReason>(each.name().into()).unwrap();
        }
        assert_eq!(skip("of_a_newer_server"), "읽지 못했습니다");
        assert_eq!(skip("download_failed"), "사진을 내려받지 못했습니다");
    }
}
