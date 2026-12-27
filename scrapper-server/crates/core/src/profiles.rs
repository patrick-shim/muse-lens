//! Canonical profile identities and portable archive path components.
use crate::{Error, Result};
use regex::Regex;
use std::sync::LazyLock;
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;

static FORBIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").expect("constant Unicode categories")
});
pub fn normalize_username(value: &str) -> Result<String> {
    let trimmed = value.trim();
    let username = trimmed
        .strip_prefix('@')
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    if username.is_empty()
        || username.len() > 30
        || [".", ".."].contains(&username.as_str())
        || !username
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._".contains(&c))
    {
        return Err(Error::invalid("The profile username is invalid."));
    }
    Ok(username)
}
pub fn normalize_folder(value: &str) -> Result<String> {
    let folder: String = value.trim().nfc().collect();
    let base = folder
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let reserved = ["con", "prn", "aux", "nul", "clock$"].contains(&base.as_str())
        || (base.len() == 4
            && (base.starts_with("com") || base.starts_with("lpt"))
            && matches!(base.as_bytes()[3], b'1'..=b'9'));
    if folder.is_empty()
        || folder.len() > 255
        || [".", ".."].contains(&folder.as_str())
        || folder.ends_with(['.', ' '])
        || folder.chars().any(|c| "<>:\"/\\|?*".contains(c))
        || FORBIDDEN.is_match(&folder)
        || reserved
        || [".instagram-tmp", ".instagram-archive-id"].contains(&folder_identity(&folder).as_str())
    {
        return Err(Error::invalid(
            "The profile folder is unsafe on macOS or Windows.",
        ));
    }
    Ok(folder)
}
pub fn validate_folder_component(value: &str) -> Result<()> {
    normalize_folder(value)?;
    if value.len() > 255 || value.trim() != value {
        return Err(Error::invalid(
            "An archive component has unsafe whitespace or length.",
        ));
    }
    Ok(())
}
/// A folder set for a profile has one spelling (NFC). Names that already exist on
/// the NAS keep theirs, so [`validate_folder_component`] accepts both forms.
pub fn validate_profile_folder(value: &str) -> Result<()> {
    validate_folder_component(value)?;
    if normalize_folder(value)? != value {
        return Err(Error::invalid(
            "The profile folder is not in its normal Unicode form.",
        ));
    }
    Ok(())
}
/// Apply the current Windows device-name rules when assigning a destination.
pub fn validate_new_folder_component(value: &str) -> Result<()> {
    validate_folder_component(value)?;
    let base = value
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_lowercase();
    let port = base
        .strip_prefix("com")
        .or_else(|| base.strip_prefix("lpt"));
    if matches!(
        base.as_str(),
        "con" | "aux" | "prn" | "nul" | "clock$" | "conin$" | "conout$"
    ) || matches!(
        port,
        Some("¹" | "²" | "³" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
    ) {
        return Err(Error::invalid(
            "The profile folder is unsafe on macOS or Windows.",
        ));
    }
    Ok(())
}

pub fn normalize_scanner_prefix(value: &str) -> Result<String> {
    let prefix: String = value.trim().nfc().collect();
    if prefix.is_empty()
        || prefix.len() > 1024
        || prefix.starts_with('/')
        || prefix.ends_with('/')
        || prefix.contains('\\')
        || FORBIDDEN.is_match(&prefix)
        || prefix
            .split('/')
            .any(|part| ["", ".", ".."].contains(&part))
    {
        return Err(Error::invalid("The Scanner path prefix is invalid."));
    }
    Ok(prefix)
}
/// Compare destination aliases without changing any stored path spelling.
pub fn folder_identity(value: &str) -> String {
    value.nfc().case_fold().nfc().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_names_are_canonical_and_safe() {
        assert_eq!(
            normalize_username(" @Sample.Account ").expect("username"),
            "sample.account"
        );
        assert_eq!(normalize_folder(" 사진모음 ").expect("NFC"), "사진모음");
        for value in [
            "CON.jpg",
            "..",
            "unsafe/name",
            "name.",
            "lpt9",
            "bad\u{200b}name",
            ".instagram-tmp",
            ".INSTAGRAM-TMP",
            ".Instagram-Archive-ID",
        ] {
            assert!(normalize_folder(value).is_err());
        }
        assert!(validate_folder_component(" folder ").is_err());
        assert!(validate_folder_component("사진-しゃしん-照片-Café").is_ok());
        assert!(validate_new_folder_component("COM¹-backup").is_ok());
        for legacy in ["CoM¹.jpg", "COM²", "LPT³.png"] {
            assert!(validate_folder_component(legacy).is_ok());
            assert!(validate_new_folder_component(legacy).is_err());
        }
    }

    #[test]
    fn a_profile_folder_has_one_spelling_but_a_name_on_the_nas_keeps_its_own() {
        for folder in ["소나무", "がぞう", "照片-Café", "plain"] {
            assert!(validate_profile_folder(folder).is_ok());
            let decomposed: String = folder.nfd().collect();
            assert!(validate_folder_component(&decomposed).is_ok());
            assert_eq!(
                validate_profile_folder(&decomposed).is_ok(),
                decomposed == folder
            );
        }
        for folder in ["", " 소나무", "소나무 ", "a/b", "CON"] {
            assert!(validate_profile_folder(folder).is_err());
        }
    }

    #[test]
    fn destination_aliases_cover_existing_decomposed_spellings() {
        for canonical in ["사진모음", "がぞう", "照片-Café"] {
            let decomposed: String = canonical.nfd().collect();
            assert_eq!(folder_identity(canonical), folder_identity(&decomposed));
        }
        assert_eq!(
            folder_identity("写真-Café"),
            folder_identity("写真-CAFE\u{301}")
        );
        assert_ne!(folder_identity("写真-一"), folder_identity("写真-二"));
    }
}
