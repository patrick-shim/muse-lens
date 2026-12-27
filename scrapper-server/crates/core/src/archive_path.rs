//! Exact locations shared by native clients and the archive catalog.
//! Rendering a path does not grant filesystem access. The worker uses openat.
use crate::{
    Error, Result,
    profiles::{folder_identity, validate_folder_component, validate_new_folder_component},
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
    Linux,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ArchivePath {
    archive: Uuid,
    relative: String,
}

fn invalid() -> Error {
    Error::invalid("The archive root or relative path is invalid.")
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

    pub fn resolve(&self, archive: Uuid, platform: Platform, root: &str) -> Result<String> {
        if self.archive != archive || root.is_empty() || root.len() > 131072 {
            return Err(invalid());
        }
        if platform == Platform::Windows {
            for part in self.relative.split('/') {
                validate_new_folder_component(part)?;
            }
            let tail = if let Some(unc) = root.strip_prefix(r"\\") {
                if unc.contains(r"\\") {
                    return Err(invalid());
                }
                let mut parts = unc.split('\\');
                validate_new_folder_component(parts.next().ok_or_else(invalid)?)?;
                validate_new_folder_component(parts.next().ok_or_else(invalid)?)?;
                parts.collect::<Vec<_>>().join(r"\")
            } else if root.as_bytes()[0].is_ascii_alphabetic() && root[1..].starts_with(r":\") {
                root[3..].to_string()
            } else {
                return Err(invalid());
            };
            if !tail.is_empty() {
                for part in tail.strip_suffix('\\').unwrap_or(&tail).split('\\') {
                    validate_new_folder_component(part)?;
                }
            }
            let path = format!(
                "{}\\{}",
                root.strip_suffix('\\').unwrap_or(root),
                self.relative.replace('/', r"\")
            );
            if path.encode_utf16().count() >= 32767 {
                return Err(invalid());
            }
            return Ok(path);
        }
        let tail = root.strip_prefix('/').ok_or_else(invalid)?;
        if !tail.is_empty() {
            for part in tail.strip_suffix('/').unwrap_or(tail).split('/') {
                if matches!(part, "" | "." | "..") || part.contains('\0') || part.len() > 255 {
                    return Err(invalid());
                }
            }
        }
        let path = format!(
            "{}/{}",
            root.strip_suffix('/').unwrap_or(root),
            self.relative
        );
        if path.len()
            >= if platform == Platform::Mac {
                1024
            } else {
                4096
            }
        {
            return Err(invalid());
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_normalization::UnicodeNormalization;

    #[test]
    fn portable_round_trip_keeps_exact_names_and_root() {
        let id = Uuid::new_v4();
        let name = "사진-Café/がぞう-ガ/照片-한글-📷.jpg";
        let nfd: String = name.nfd().collect();
        let original = ArchivePath::stored(id, &nfd).unwrap();
        let new = ArchivePath::destination(id, name).unwrap();
        assert_eq!(original.reservation_key(), new.reservation_key());
        assert_ne!(original.relative(), new.relative());
        assert!(new.resolve(Uuid::new_v4(), Platform::Mac, "/").is_err());
        for root in [r"C:\", r"Z:\사진", r"\\nas\사진\原本\"] {
            let absolute = original.resolve(id, Platform::Windows, root).unwrap();
            let wide: Vec<_> = absolute.encode_utf16().collect();
            assert_eq!(
                String::from_utf16(&wide).unwrap(),
                format!(
                    "{}\\{}",
                    root.trim_end_matches('\\'),
                    nfd.replace('/', r"\")
                )
            );
        }
        for os in [Platform::Mac, Platform::Linux] {
            assert_eq!(
                original.resolve(id, os, "/mnt/写真/").unwrap(),
                format!("/mnt/写真/{nfd}")
            );
        }
    }

    #[test]
    fn reject_unsafe_roots_components_and_lengths() {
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
        let long = ArchivePath::destination(
            id,
            &format!("{}a.jpg", format!("{}/", "a".repeat(200)).repeat(6)),
        )
        .unwrap();
        assert!(long.resolve(id, Platform::Mac, "/mnt").is_err());
        assert!(long.resolve(id, Platform::Linux, "/mnt").is_ok());
        assert!(long.resolve(id, Platform::Windows, r"\\host\share").is_ok());
        for bad in [
            r"C:",
            r"\\nas",
            r"\\?\C:\",
            r"\\.\pipe",
            r"\\nas\share\..",
            r"C:\\root",
            r"D:\C:",
        ] {
            assert!(long.resolve(id, Platform::Windows, bad).is_err());
        }
        for bad in ["mnt", "//host", "/mnt/../root", "/mnt//root"] {
            assert!(long.resolve(id, Platform::Linux, bad).is_err());
        }
    }
}
