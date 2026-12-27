//! Where a photo lies in the archive, below its root. Only the server knows the root, so
//! nothing here can turn a location into a path that a client could open.
use crate::{
    Error, Result,
    profiles::{folder_identity, validate_folder_component, validate_new_folder_component},
};
use uuid::Uuid;

#[derive(Clone, PartialEq, Eq)]
pub struct ArchivePath {
    archive: Uuid,
    relative: String,
}

fn invalid() -> Error {
    Error::invalid("The archive or the relative path is invalid.")
}

impl ArchivePath {
    pub fn stored(archive: Uuid, relative: &str) -> Result<Self> {
        if archive.is_nil() || relative.len() >= 4096 {
            return Err(invalid());
        }
        for part in relative.split('/') {
            validate_folder_component(part)?;
        }
        Ok(Self {
            archive,
            relative: relative.into(),
        })
    }

    pub fn destination(archive: Uuid, relative: &str) -> Result<Self> {
        let path = Self::stored(archive, relative)?;
        for part in relative.split('/') {
            validate_new_folder_component(part)?;
        }
        Ok(path)
    }

    pub fn relative(&self) -> &str {
        &self.relative
    }

    /// Reservation only. Never use this value as the stored pathname.
    pub fn reservation_key(&self) -> (Uuid, String) {
        (self.archive, folder_identity(&self.relative))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_normalization::UnicodeNormalization;

    #[test]
    fn a_name_is_kept_exactly_and_reserved_once() {
        let id = Uuid::new_v4();
        let name = "사진-Café/がぞう-ガ/照片-한글-📷.jpg";
        let nfd: String = name.nfd().collect();
        let original = ArchivePath::stored(id, &nfd).unwrap();
        let new = ArchivePath::destination(id, name).unwrap();
        assert_eq!(original.reservation_key(), new.reservation_key());
        assert_ne!(original.relative(), new.relative());
    }

    #[test]
    fn reject_unsafe_components() {
        let id = Uuid::new_v4();
        for name in [
            "",
            "/",
            "/file",
            "x//y",
            "x/..",
            "x/./y",
            "x/COM¹.jpg",
            "Nul .png",
            "conout$",
            "folder/name.",
            "name ",
            "x/y:z",
            r"\host\share",
            "folder/a\0b",
            "LPT9",
            &"界".repeat(86),
        ] {
            assert!(ArchivePath::destination(id, name).is_err());
        }
    }
}
