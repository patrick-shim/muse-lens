//! What a skipped post says about opening it once more. Which posts a collection opens
//! again is decided from this and from the tries so far, on the server for every computer.
use crate::contracts::discovery::PostDeferRequestReason as Reason;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outlook {
    /// It may work the next time.
    Passing,
    /// The list does not show the post any more. It is looked for once more, and after that only
    /// when the owner asks.
    Gone,
    /// The post was never proven to belong to the profile, so nothing is downloaded from it.
    Foreign,
}
const REASONS: [Reason; 9] = [
    Reason::AnalysisFailed,
    Reason::NavigationFailed,
    Reason::PublicationUnavailable,
    Reason::MediaUnavailable,
    Reason::CarouselIncomplete,
    Reason::DownloadFailed,
    Reason::OwnershipUnverified,
    Reason::MembershipUnverified,
    Reason::MembershipUnavailable,
];

/// A video is no reason: a post with videos is finished once its photos are.
pub fn outlook(reason: Reason) -> Outlook {
    match reason {
        Reason::AnalysisFailed
        | Reason::PublicationUnavailable
        | Reason::MediaUnavailable
        | Reason::CarouselIncomplete
        | Reason::DownloadFailed => Outlook::Passing,
        // An app skips for this only after it searched the whole profile for the post.
        Reason::NavigationFailed => Outlook::Gone,
        Reason::OwnershipUnverified
        | Reason::MembershipUnverified
        | Reason::MembershipUnavailable => Outlook::Foreign,
    }
}
/// The stored names of the reasons with this outlook.
pub fn reasons(wanted: Outlook) -> Vec<&'static str> {
    REASONS
        .iter()
        .filter(|reason| outlook(**reason) == wanted)
        .map(Reason::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_has_one_outlook() {
        assert_eq!(reasons(Outlook::Gone), ["navigation_failed"]);
        let all = [Outlook::Passing, Outlook::Gone, Outlook::Foreign].map(reasons);
        assert_eq!(all.concat().len(), REASONS.len());
        assert!(all[0].contains(&"download_failed") && all[0].contains(&"analysis_failed"));
    }
}
