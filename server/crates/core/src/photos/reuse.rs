//! Collected bytes that may already be on the NAS. A file there with exactly these bytes is
//! linked, and without one the photo is stored. Nothing else counts, also not why a file is
//! gone.
use crate::{
    names::photo_names::collision_key,
    photos::media::{ByteIdentity, KnownPlace},
};

/// How collected bytes compare with a recorded photo. Similar looks never count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Same,
    /// Everything recorded agrees, but an old record has no SHA-512. Only hashing the
    /// file itself can prove that the bytes are the same.
    Unproven,
    Different,
}
pub fn compare(
    collected: &ByteIdentity,
    byte_size: u64,
    sha256: &str,
    sha512: Option<&str>,
    blake3: &str,
) -> Match {
    let agree = collected.byte_size == byte_size
        && collected.sha256 == sha256
        && collected.blake3 == blake3
        && sha512.is_none_or(|hash| hash == collected.sha512);
    match (agree, sha512) {
        (false, _) => Match::Different,
        (true, Some(_)) => Match::Same,
        (true, None) => Match::Unproven,
    }
}

/// The place that gets the standard name of the post when a photo on the NAS is linked for
/// the first time and never had one: a place in the folder of the profile, otherwise the
/// oldest one.
pub fn place_to_rename<'a>(
    places: &'a [KnownPlace],
    profile_folder: &str,
) -> Option<&'a KnownPlace> {
    let own_folder = collision_key(profile_folder) + "/";
    places.iter().min_by_key(|place| {
        let folder = collision_key(&place.folder) + "/";
        (!folder.starts_with(&own_folder), place.id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_needs_size_and_all_three_hashes() {
        let bytes = ByteIdentity {
            byte_size: 4,
            sha256: "a".repeat(64),
            sha512: "b".repeat(128),
            blake3: "c".repeat(64),
        };
        let (a, b, c, x) = (
            "a".repeat(64),
            "b".repeat(128),
            "c".repeat(64),
            "0".repeat(64),
        );
        let long = "0".repeat(128);
        for (size, sha256, sha512, blake3, expected) in [
            (4, &a, Some(&b), &c, Match::Same),
            (4, &a, None, &c, Match::Unproven),
            (5, &a, Some(&b), &c, Match::Different),
            (4, &x, Some(&b), &c, Match::Different),
            (4, &a, Some(&long), &c, Match::Different),
            (4, &a, Some(&b), &x, Match::Different),
            (4, &a, None, &x, Match::Different),
        ] {
            let sha512 = sha512.map(String::as_str);
            assert_eq!(compare(&bytes, size, sha256, sha512, blake3), expected);
        }
    }
    #[test]
    fn one_place_gets_the_standard_name() {
        for (why, places, renamed) in [
            ("nothing is there", vec![], None),
            (
                "the only place, in another folder",
                vec![(5, "다른")],
                Some(5),
            ),
            ("the oldest place", vec![(9, "나"), (4, "")], Some(4)),
            (
                "the folder of the profile before an older place",
                vec![(4, "나"), (9, "소나무")],
                Some(9),
            ),
            (
                "a folder in the folder of the profile",
                vec![(4, "나"), (9, "소나무/2019")],
                Some(9),
            ),
            (
                "the folder of the profile in the other Unicode form",
                vec![
                    (4, "나"),
                    (9, "\u{1109}\u{1169}\u{1102}\u{1161}\u{1106}\u{116e}"),
                ],
                Some(9),
            ),
            (
                "a folder that only starts with the same letters is another folder",
                vec![(4, "나"), (9, "소나무2")],
                Some(4),
            ),
        ] {
            let places: Vec<KnownPlace> = places
                .into_iter()
                .map(|(id, folder)| KnownPlace {
                    id,
                    folder: folder.into(),
                    name: "a.jpg".into(),
                })
                .collect();
            let place = place_to_rename(&places, "소나무");
            assert_eq!(place.map(|place| place.id), renamed, "{why}");
        }
    }
}
