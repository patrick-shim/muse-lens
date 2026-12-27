//! Which caption a photo shows, which one a job may write, and in which order.
use crate::{
    limits::{MODEL_CAPTION_BYTES, OWNER_CAPTION_BYTES},
    media::AnalysisDecision,
};
use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Owner,
    Model,
    Import,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caption {
    pub id: i64,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerChange {
    /// Point the photo at the new or chosen caption.
    BecomesCurrent,
    /// Keep the typed text and show the caption that is current now.
    ChangedMeanwhile,
}
/// The owner saves a text, chooses an offered caption or goes back to an earlier one.
/// `shown` is the caption the page showed.
pub fn owner_change(current: Option<Caption>, shown: Option<i64>) -> OwnerChange {
    if current.map(|caption| caption.id) == shown {
        OwnerChange::BecomesCurrent
    } else {
        OwnerChange::ChangedMeanwhile
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// The owner pressed Regenerate while this caption was current.
    Regenerate { started_from: Option<i64> },
    /// An automatic job, also from an app 0.00.10.
    Automatic,
}
/// The state of the photo and of the job when its text arrives.
#[derive(Clone, Copy, Debug)]
pub struct Finish {
    pub request: Request,
    pub current: Option<Caption>,
    pub photo_present: bool,
    pub lease_until: DateTime<Utc>,
    pub now: DateTime<Utc>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finished {
    BecomesCurrent,
    /// Keep it beside the current caption.
    Offered,
    /// The lease ended. The text is not accepted.
    LeaseEnded,
    /// The photo was removed meanwhile. Drop the job.
    PhotoRemoved,
}
pub fn finish(job: Finish) -> Finished {
    if job.now >= job.lease_until {
        return Finished::LeaseEnded;
    }
    if !job.photo_present {
        return Finished::PhotoRemoved;
    }
    let replaces = match (job.request, job.current) {
        (Request::Automatic, current) => current.is_none(),
        (Request::Regenerate { started_from }, None) => started_from.is_none(),
        (Request::Regenerate { started_from }, Some(current)) => {
            current.origin != Origin::Owner && started_from == Some(current.id)
        }
    };
    if replaces {
        Finished::BecomesCurrent
    } else {
        Finished::Offered
    }
}

/// Pixel size and the three perceptual hashes. Unknown hashes are equal to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub width: u32,
    pub height: u32,
    /// pHash, dHash and aHash.
    pub hashes: Option<[u64; 3]>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterEdit {
    /// Only file information changed. The new photo gets this caption as its current one,
    /// marked as carried over.
    CarryOver(i64),
    /// The photo has no caption. Show this one, written by the owner, beside it.
    Offer(i64),
    WithoutCaption,
}
/// The owner edited a file. `written` is the newest caption the owner wrote for the old
/// photo.
pub fn after_edit(
    old: Look,
    new: Look,
    current: Option<Caption>,
    written: Option<i64>,
) -> AfterEdit {
    let same_picture = old.hashes.is_some() && old == new;
    match (current, written) {
        (Some(caption), _) if same_picture => AfterEdit::CarryOver(caption.id),
        (_, Some(id)) => AfterEdit::Offer(id),
        (_, None) => AfterEdit::WithoutCaption,
    }
}

/// Order of work, the first one first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Regenerate,
    NewPhoto,
    OlderPhoto,
}
/// How a photo came to the NAS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddedVia {
    Collected,
    Owner,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomaticCaption {
    Write,
    /// The server looks for a person first. The result never affects storage.
    CheckForPerson,
    No,
}
/// Whether a photo gets a caption without being asked for. Regenerate needs no check.
pub fn automatic_caption(
    has_caption: bool,
    via: AddedVia,
    person: Option<AnalysisDecision>,
) -> AutomaticCaption {
    use AnalysisDecision::{Human, NoHuman, Uncertain};
    match (has_caption, via, person) {
        (true, ..) => AutomaticCaption::No,
        (_, AddedVia::Collected, _) => AutomaticCaption::Write,
        (_, AddedVia::Owner, None) => AutomaticCaption::CheckForPerson,
        (_, AddedVia::Owner, Some(Human | Uncertain)) => AutomaticCaption::Write,
        (_, AddedVia::Owner, Some(NoHuman)) => AutomaticCaption::No,
    }
}

/// Text the owner wrote, with line breaks. Its length in tokens never blocks saving.
pub fn owner_text_is_valid(text: &str) -> bool {
    text.len() <= OWNER_CAPTION_BYTES
        && !text.trim().is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}
/// Bound of text from a model. Its style is checked by [`crate::training`].
pub fn model_text_is_valid(text: &str) -> bool {
    text.len() <= MODEL_CAPTION_BYTES
        && !text.trim().is_empty()
        && !text.chars().any(char::is_control)
}
/// CLIP content tokens to show beside the text. None when they cannot be counted.
pub fn tokens_to_show(text: &str) -> Option<usize> {
    let line = text.replace(['\n', '\r', '\t'], " ");
    Some(crate::clip::tokens(&line)).filter(|count| *count != usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: Option<Caption> = caption(1, Origin::Owner);
    const MODEL: Option<Caption> = caption(1, Origin::Model);
    const IMPORT: Option<Caption> = caption(1, Origin::Import);
    const fn caption(id: i64, origin: Origin) -> Option<Caption> {
        Some(Caption { id, origin })
    }
    fn time(second: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(second, 0).unwrap()
    }
    fn finished(request: Request, current: Option<Caption>) -> Finished {
        finish(Finish {
            request,
            current,
            photo_present: true,
            lease_until: time(10),
            now: time(9),
        })
    }

    #[test]
    fn a_change_by_the_owner_needs_the_caption_that_was_shown() {
        for current in [None, OWNER, MODEL, IMPORT] {
            let shown = current.map(|caption| caption.id);
            assert_eq!(owner_change(current, shown), OwnerChange::BecomesCurrent);
            for other in [None, Some(1), Some(2)] {
                if other != shown {
                    assert_eq!(owner_change(current, other), OwnerChange::ChangedMeanwhile);
                }
            }
        }
    }
    #[test]
    fn regenerated_text_replaces_only_an_unchanged_model_or_imported_caption() {
        use Finished::*;
        for (current, started_from, expected) in [
            (None, None, BecomesCurrent),
            (MODEL, Some(1), BecomesCurrent),
            (IMPORT, Some(1), BecomesCurrent),
            (OWNER, Some(1), Offered),
            (MODEL, Some(2), Offered),
            (MODEL, None, Offered),
            (OWNER, None, Offered),
            (None, Some(1), Offered),
        ] {
            let result = finished(Request::Regenerate { started_from }, current);
            assert_eq!(result, expected, "{current:?} from {started_from:?}");
        }
    }
    #[test]
    fn automatic_text_fills_only_a_photo_without_a_caption() {
        assert_eq!(finished(Request::Automatic, None), Finished::BecomesCurrent);
        for current in [OWNER, MODEL, IMPORT] {
            assert_eq!(finished(Request::Automatic, current), Finished::Offered);
        }
    }
    #[test]
    fn a_late_job_and_a_removed_photo_change_nothing() {
        for request in [
            Request::Automatic,
            Request::Regenerate { started_from: None },
        ] {
            for (now, photo_present, expected) in [
                (9, true, Finished::BecomesCurrent),
                (10, true, Finished::LeaseEnded),
                (11, false, Finished::LeaseEnded),
                (9, false, Finished::PhotoRemoved),
            ] {
                let job = Finish {
                    request,
                    current: None,
                    photo_present,
                    lease_until: time(10),
                    now: time(now),
                };
                assert_eq!(finish(job), expected);
            }
        }
    }
    /// Owner edits, model results and choices in any order: what the owner wrote or chose
    /// last is never hidden by a model.
    #[test]
    fn no_order_of_events_hides_a_caption_of_the_owner() {
        // Each digit is one event: 0 owner writes, 1 regenerate starts, 2 it ends,
        // 3 an automatic job ends, 4 an owner writes on an outdated page.
        for order in 0..5_usize.pow(6) {
            let (mut current, mut next) = (None::<Caption>, 1);
            let (mut started, mut before) = (None, None);
            let mut rest = order;
            for _ in 0..6 {
                let (event, shown) = (rest % 5, current.map(|caption| caption.id));
                rest /= 5;
                let accepted = match event {
                    0 => owner_change(current, shown) == OwnerChange::BecomesCurrent,
                    1 => {
                        started = Some(shown);
                        continue;
                    }
                    2 => match started.take() {
                        Some(started_from) => {
                            finished(Request::Regenerate { started_from }, current)
                                == Finished::BecomesCurrent
                        }
                        None => continue,
                    },
                    3 => finished(Request::Automatic, current) == Finished::BecomesCurrent,
                    _ => owner_change(current, before) == OwnerChange::BecomesCurrent,
                };
                let by_owner = matches!(event, 0 | 4);
                if accepted {
                    assert!(
                        by_owner || current.is_none_or(|caption| caption.origin != Origin::Owner)
                    );
                    before = shown;
                    current = caption(
                        next,
                        if by_owner {
                            Origin::Owner
                        } else {
                            Origin::Model
                        },
                    );
                    next += 1;
                }
            }
        }
    }
    #[test]
    fn an_edit_of_file_information_keeps_the_caption() {
        let look = Look {
            width: 1080,
            height: 1350,
            hashes: Some([1, 2, 3]),
        };
        for current in [OWNER, MODEL, IMPORT] {
            assert_eq!(
                after_edit(look, look, current, None),
                AfterEdit::CarryOver(1)
            );
        }
        assert_eq!(after_edit(look, look, None, Some(7)), AfterEdit::Offer(7));
        assert_eq!(
            after_edit(look, look, None, None),
            AfterEdit::WithoutCaption
        );
    }
    #[test]
    fn an_edit_of_the_picture_only_offers_what_the_owner_wrote() {
        let look = Look {
            width: 1080,
            height: 1350,
            hashes: Some([1, 2, 3]),
        };
        let unknown = Look {
            hashes: None,
            ..look
        };
        for (old, new) in [
            (
                look,
                Look {
                    width: 1081,
                    ..look
                },
            ),
            (
                look,
                Look {
                    height: 1351,
                    ..look
                },
            ),
            (
                look,
                Look {
                    hashes: Some([0, 2, 3]),
                    ..look
                },
            ),
            (
                look,
                Look {
                    hashes: Some([1, 0, 3]),
                    ..look
                },
            ),
            (
                look,
                Look {
                    hashes: Some([1, 2, 0]),
                    ..look
                },
            ),
            (look, unknown),
            (unknown, unknown),
        ] {
            assert_eq!(after_edit(old, new, OWNER, Some(1)), AfterEdit::Offer(1));
            assert_eq!(after_edit(old, new, MODEL, Some(7)), AfterEdit::Offer(7));
            assert_eq!(after_edit(old, new, MODEL, None), AfterEdit::WithoutCaption);
        }
    }
    #[test]
    fn regenerate_comes_first_and_older_photos_last() {
        let mut work = [
            Priority::OlderPhoto,
            Priority::Regenerate,
            Priority::NewPhoto,
        ];
        work.sort();
        assert_eq!(
            work,
            [
                Priority::Regenerate,
                Priority::NewPhoto,
                Priority::OlderPhoto
            ]
        );
    }
    #[test]
    fn automatic_captions_are_for_photos_of_people() {
        use {AnalysisDecision::*, AutomaticCaption::*};
        for (via, person, expected) in [
            (AddedVia::Collected, None, Write),
            (AddedVia::Collected, Some(Human), Write),
            (AddedVia::Collected, Some(Uncertain), Write),
            (AddedVia::Owner, None, CheckForPerson),
            (AddedVia::Owner, Some(Human), Write),
            (AddedVia::Owner, Some(Uncertain), Write),
            (AddedVia::Owner, Some(NoHuman), No),
        ] {
            assert_eq!(automatic_caption(false, via, person), expected);
            assert_eq!(automatic_caption(true, via, person), No);
        }
    }
    #[test]
    fn text_bounds() {
        for text in ["비", "first\nsecond\r\n\tthird", &"a".repeat(65_536)] {
            assert!(owner_text_is_valid(text));
        }
        for text in ["", " \n ", "a\0b", "a\u{7}b", &"a".repeat(65_537)] {
            assert!(!owner_text_is_valid(text));
        }
        assert!(model_text_is_valid(&"a".repeat(4_096)));
        for text in ["", "  ", "a\nb", "a\tb", &"a".repeat(4_097)] {
            assert!(!model_text_is_valid(text));
        }
    }
    #[test]
    fn token_count_is_shown_when_it_can_be_counted() {
        assert_eq!(tokens_to_show("A photo of a cat."), Some(6));
        assert_eq!(tokens_to_show("A photo\nof a cat."), Some(6));
        assert_eq!(tokens_to_show(&"blue ".repeat(66)), Some(66));
        assert_eq!(tokens_to_show("파란 벽"), None);
    }
}
