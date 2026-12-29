//! Names of photos on the NAS: the standard name, a free name beside a taken one, and
//! when two names collide. Nothing here reads an identity out of a name.
use crate::{
    Error, Result,
    names::profiles::{folder_identity, normalize_username, validate_new_folder_component},
};
use chrono::NaiveDate;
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

/// The trash of the archive. Each file in it has the ID of its place as its name.
pub const TRASH_FOLDER: &str = ".muselens-trash";
/// Where a file waits in the trash. The place ID keeps names from meeting.
pub fn trash_path(place: i64) -> String {
    format!("{TRASH_FOLDER}/{place}")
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

#[cfg(test)]
mod tests;
