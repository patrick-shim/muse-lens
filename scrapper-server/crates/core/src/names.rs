//! Names of photos on the NAS: the standard name, a free name beside a taken one, and
//! when two names collide. Nothing here reads an identity out of a name.
use crate::{
    Error, Result,
    profiles::{folder_identity, normalize_username, validate_new_folder_component},
};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use regex::Regex;
use std::sync::LazyLock;

/// Longest name that every supported system accepts, in UTF-8 bytes.
const NAME_BYTES: usize = 255;
const EXTENSION_BYTES: usize = 5;
/// Highest slide number of the wire contract.
const SLIDES: u32 = 10_000;

static STANDARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^([0-9]{4}-[0-9]{2}-[0-9]{2})_[a-z0-9._]{1,30}_[A-Za-z0-9_-]{1,64}_(0[1-9]|[1-9][0-9]{1,4})(?:-([1-9][0-9]*))?\.[a-z0-9]{1,5}$",
    )
    .expect("constant name pattern")
});

/// The publication date in the time zone recorded with the post.
pub fn publication_day(published_at: DateTime<Utc>, zone: Tz) -> NaiveDate {
    published_at.with_timezone(&zone).date_naive()
}

/// `date_account_postcode_number.ext`. The extension is the one of the actual format,
/// with or without its dot.
pub fn standard_name(
    day: NaiveDate,
    account: &str,
    post_code: &str,
    slide: u32,
    extension: &str,
) -> Result<String> {
    let extension = extension
        .strip_prefix('.')
        .unwrap_or(extension)
        .to_ascii_lowercase();
    let name = format!("{day}_{account}_{post_code}_{slide:02}.{extension}");
    if normalize_username(account)? != account
        || !(1..=SLIDES).contains(&slide)
        || !is_standard(&name)
    {
        return Err(Error::invalid(
            "The parts of the standard photo name are invalid.",
        ));
    }
    validate_new_folder_component(&name)?;
    Ok(name)
}

/// Whether a name has the standard form, also with `-2` and so on. It says nothing about
/// which post the photo belongs to.
pub fn is_standard(name: &str) -> bool {
    STANDARD.captures(name).is_some_and(|parts| {
        parts[1].parse::<NaiveDate>().is_ok() && parts.get(3).is_none_or(|n| n.as_str() != "1")
    })
}

fn is_extension(text: &str) -> bool {
    (1..=EXTENSION_BYTES).contains(&text.len()) && text.bytes().all(|c| c.is_ascii_alphanumeric())
}

/// The same name with `-number` before the extension. One leaves the name unchanged. The
/// spelling is kept. Only a name that would become too long loses the end of its stem.
pub fn numbered(name: &str, number: u32) -> String {
    if number <= 1 {
        return name.to_owned();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && is_extension(&name[dot + 1..]) => name.split_at(dot),
        _ => (name, ""),
    };
    let tail = format!("-{number}{extension}");
    let mut end = stem.len().min(NAME_BYTES - tail.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{tail}", &stem[..end])
}

/// Compares names and paths only to detect that macOS or Windows cannot hold both. Equal
/// keys never prove equal files.
pub fn collision_key(path: &str) -> String {
    folder_identity(path)
}

/// Where a file waits in the trash. The place ID keeps names from meeting.
pub fn trash_path(place: i64) -> String {
    format!(".scrapper-trash/{place}")
}

/// What holds a name now: a file on the NAS, an open intent, or a place that has not ended,
/// also when its file is missing. A name used in the past is free, and a place that is
/// being moved does not hold its own name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Nobody,
    /// A file with exactly the bytes that need the name, found on the NAS now. A row in the
    /// database is not enough.
    SameBytes,
    /// A place of the same photo whose file is missing.
    SamePhotoMissing,
    Other,
}
/// Everything found under a name and under any other spelling with the same
/// [`collision_key`]. Fill it from the NAS and the database now, after finishing the open
/// intents that can be finished.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NameUse {
    /// An open intent other than the one of this operation.
    pub open_intent: bool,
    /// A file with exactly the bytes that need the name.
    pub same_file: bool,
    pub other_file: bool,
    /// A place of the same photo that has not ended and whose file is not there now,
    /// whatever its row says. Only for storing a photo. When another place of the photo is
    /// moved or restored to this name, give it as `other_place`.
    pub own_missing_place: bool,
    /// Any other place that has not ended.
    pub other_place: bool,
}
impl NameUse {
    /// A file that is about to move away proves nothing, and a missing file can be put back
    /// only where nothing else is.
    pub fn holder(self) -> Holder {
        if self.open_intent {
            Holder::Other
        } else if self.same_file {
            Holder::SameBytes
        } else if self.other_file || self.other_place {
            Holder::Other
        } else if self.own_missing_place {
            Holder::SamePhotoMissing
        } else {
            Holder::Nobody
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameChoice {
    /// Free. Create it without replacing anything.
    Free(String),
    /// The photo is already there under this name, maybe in another spelling.
    AlreadyThere(String),
    /// The missing file of the photo was here. Write it to the path of that place, whose
    /// spelling can differ from this one, without replacing anything, and keep the place. That clears its absence and its question.
    PutBack(String),
}

/// The wanted name, or the first of `-2`, `-3` and so on that nothing else holds. `holder`
/// must answer as [`NameUse::holder`] does. This looks only at names, so look first whether
/// the photo is on the NAS under any other one.
pub fn choose_name(wanted: &str, mut holder: impl FnMut(&str) -> Holder) -> NameChoice {
    let mut number = 1;
    loop {
        let name = numbered(wanted, number);
        match holder(&name) {
            Holder::Nobody => return NameChoice::Free(name),
            Holder::SameBytes => return NameChoice::AlreadyThere(name),
            Holder::SamePhotoMissing => return NameChoice::PutBack(name),
            Holder::Other => number += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_normalization::UnicodeNormalization;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn standard_name_matches_the_specified_example() {
        let name = standard_name(day("2026-02-22"), "sample.account", "AbCdEfGh123", 7, "jpg");
        assert_eq!(
            name.unwrap(),
            "2026-02-22_sample.account_AbCdEfGh123_07.jpg"
        );
    }
    #[test]
    fn standard_name_keeps_the_post_code_case_and_lowers_the_extension() {
        for (slide, extension, expected) in [
            (1, ".JPG", "2026-01-02_a.b_c_xY-_Z_01.jpg"),
            (10, "webp", "2026-01-02_a.b_c_xY-_Z_10.webp"),
            (123, ".heic", "2026-01-02_a.b_c_xY-_Z_123.heic"),
        ] {
            let name = standard_name(day("2026-01-02"), "a.b_c", "xY-_Z", slide, extension);
            assert_eq!(name.unwrap(), expected);
        }
    }
    #[test]
    fn standard_name_refuses_parts_that_could_change_the_path() {
        let good = ("account", "Code", 1, "jpg");
        for (account, code, slide, extension) in [
            ("", good.1, good.2, good.3),
            ("a/b", good.1, good.2, good.3),
            ("Account", good.1, good.2, good.3),
            ("..", good.1, good.2, good.3),
            (good.0, "", good.2, good.3),
            (good.0, "a.b", good.2, good.3),
            (good.0, "../x", good.2, good.3),
            (good.0, "코드", good.2, good.3),
            (good.0, good.1, 0, good.3),
            (good.0, good.1, 10_001, good.3),
            (good.0, good.1, good.2, ""),
            (good.0, good.1, good.2, "."),
            (good.0, good.1, good.2, "tar.gz"),
            (good.0, good.1, good.2, "jp/g"),
            (good.0, good.1, good.2, "toolong"),
        ] {
            assert!(standard_name(day("2026-01-02"), account, code, slide, extension).is_err());
        }
        let far = NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap();
        assert!(standard_name(far, good.0, good.1, good.2, good.3).is_err());
    }
    #[test]
    fn publication_day_uses_the_recorded_zone() {
        let at = "2026-02-21T15:30:00Z".parse().unwrap();
        for (zone, expected) in [
            (chrono_tz::Asia::Seoul, "2026-02-22"),
            (chrono_tz::UTC, "2026-02-21"),
            (chrono_tz::America::Los_Angeles, "2026-02-21"),
        ] {
            assert_eq!(publication_day(at, zone), day(expected));
        }
    }
    #[test]
    fn standard_form_is_recognized_without_a_meaning() {
        for name in [
            "2026-02-22_sample.account_AbCdEfGh123_07.jpg",
            "2026-02-22_sample.account_AbCdEfGh123_07-2.jpg",
            "2026-02-22_a_b_c-_d_123-14.webp",
        ] {
            assert!(is_standard(name), "{name}");
        }
        for name in [
            "IMG_0001.jpg",
            "2026-02-30_account_Code_01.jpg",
            "2026-02-22_account_Code_1.jpg",
            "2026-02-22_account_Code_00.jpg",
            "2026-02-22_account_Code_007.jpg",
            "2026-02-22_account_Code_01-1.jpg",
            "2026-02-22_account_Code_01-02.jpg",
            "2026-02-22_account_Code_01.JPG",
            "2026-02-22_account_Code_01",
            "2026-02-22_account_Code_01 (1).jpg",
            "2026-02-22_소나무_Code_01.jpg",
            "x2026-02-22_account_Code_01.jpg",
            "2026-02-22_account_Code_01.jpg\n",
        ] {
            assert!(!is_standard(name), "{name}");
        }
    }
    #[test]
    fn numbers_go_before_the_extension_and_keep_the_spelling() {
        let decomposed: String = "사진-が.jpg".nfd().collect();
        for (name, number, expected) in [
            ("a.jpg", 1, "a.jpg".to_owned()),
            ("a.jpg", 2, "a-2.jpg".to_owned()),
            ("a.b.JPG", 12, "a.b-12.JPG".to_owned()),
            ("no extension", 3, "no extension-3".to_owned()),
            ("Mr. Long Sentence", 2, "Mr. Long Sentence-2".to_owned()),
            (
                &decomposed,
                2,
                format!("{}-2.jpg", decomposed.strip_suffix(".jpg").unwrap()),
            ),
        ] {
            assert_eq!(numbered(name, number), expected);
        }
    }
    #[test]
    fn a_numbered_name_never_becomes_too_long() {
        let long = format!("{}.jpg", "界".repeat(83));
        assert_eq!(long.len(), 253);
        for number in [2, 10, u32::MAX] {
            let name = numbered(&long, number);
            assert!(name.len() <= 255);
            assert!(name.starts_with("界界") && name.ends_with(&format!("-{number}.jpg")));
        }
    }
    #[test]
    fn collisions_ignore_case_and_unicode_form_only() {
        let composed = "뷰티/Café-が.JPG";
        let decomposed: String = composed.nfd().collect();
        assert_ne!(composed, decomposed);
        for other in [decomposed.as_str(), "뷰티/CAFÉ-が.jpg"] {
            assert_eq!(collision_key(composed), collision_key(other));
        }
        assert_eq!(collision_key("Straße"), collision_key("STRASSE"));
        for other in ["뷰티/Cafe-が.jpg", "뷰티/Café-か.jpg", "뷰티/Café-が.jpeg"] {
            assert_ne!(collision_key(composed), collision_key(other));
        }
    }
    #[test]
    fn a_taken_name_gets_the_next_number_and_nothing_is_replaced() {
        let name = "2026-02-22_a_Code_07.jpg";
        let holders = |taken: Vec<(&'static str, Holder)>| {
            move |wanted: &str| {
                taken
                    .iter()
                    .find(|(held, _)| collision_key(held) == collision_key(wanted))
                    .map_or(Holder::Nobody, |(_, holder)| *holder)
            }
        };
        let free = |name: &str| NameChoice::Free(name.to_owned());
        assert_eq!(choose_name(name, holders(vec![])), free(name));
        assert_eq!(
            choose_name(
                name,
                holders(vec![
                    ("2026-02-22_A_code_07.JPG", Holder::Other),
                    ("2026-02-22_a_Code_07-2.jpg", Holder::Other),
                ])
            ),
            free("2026-02-22_a_Code_07-3.jpg")
        );
        // A gap is used again: only the present state counts.
        assert_eq!(
            choose_name(
                name,
                holders(vec![
                    (name, Holder::Other),
                    ("2026-02-22_a_Code_07-3.jpg", Holder::Other),
                ])
            ),
            free("2026-02-22_a_Code_07-2.jpg")
        );
        assert_eq!(
            choose_name(
                name,
                holders(vec![
                    (name, Holder::Other),
                    ("2026-02-22_a_Code_07-2.jpg", Holder::SameBytes),
                ])
            ),
            NameChoice::AlreadyThere("2026-02-22_a_Code_07-2.jpg".into())
        );
        for (taken, expected) in [
            (
                vec![(name, Holder::SamePhotoMissing)],
                NameChoice::PutBack(name.into()),
            ),
            (
                vec![("2026-02-22_a_Code_07-2.jpg", Holder::SamePhotoMissing)],
                NameChoice::Free(name.into()),
            ),
        ] {
            assert_eq!(choose_name(name, holders(taken)), expected);
        }
        // Without its file the photo is not there, so it must be written and not skipped.
        assert_eq!(
            choose_name(
                name,
                holders(vec![
                    (name, Holder::Other),
                    ("2026-02-22_a_Code_07-2.jpg", Holder::SamePhotoMissing),
                ])
            ),
            NameChoice::PutBack("2026-02-22_a_Code_07-2.jpg".into())
        );
    }

    #[test]
    fn what_is_at_a_name_decides_in_a_fixed_order() {
        let at = |found: &str| {
            let has = |letter| found.contains(letter);
            NameUse {
                open_intent: has('i'),
                same_file: has('s'),
                other_file: has('o'),
                own_missing_place: has('m'),
                other_place: has('p'),
            }
            .holder()
        };
        for (found, expected) in [
            ("", Holder::Nobody),
            ("s", Holder::SameBytes),
            ("m", Holder::SamePhotoMissing),
            ("o", Holder::Other),
            ("p", Holder::Other),
            ("i", Holder::Other),
            // Another file took the name of the missing one, so it cannot be put back.
            ("mo", Holder::Other),
            ("mp", Holder::Other),
            ("mi", Holder::Other),
            // The file may leave with the intent.
            ("si", Holder::Other),
            ("ms", Holder::SameBytes),
            ("sp", Holder::SameBytes),
        ] {
            assert_eq!(at(found), expected, "{found}");
        }
    }
}
