//! The signed description of one release.
use crate::{Refused, Result, TrustedKeys};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

/// A manifest above this size is not one of ours.
pub const MANIFEST_BYTES: u64 = 64 * 1024;
/// No package is larger. The limit keeps a bad description from filling a disk.
pub const PACKAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The systems a release has packages for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    MacArm64,
    WindowsX64,
    WindowsArm64,
    LinuxX64,
    Server,
}

impl Target {
    pub const ALL: [Self; 5] = [
        Self::MacArm64,
        Self::WindowsX64,
        Self::WindowsArm64,
        Self::LinuxX64,
        Self::Server,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::MacArm64 => "mac-arm64",
            Self::WindowsX64 => "windows-x64",
            Self::WindowsArm64 => "windows-arm64",
            Self::LinuxX64 => "linux-x64",
            Self::Server => "server-linux-x64",
        }
    }
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.name() == name)
    }
    /// The system of the running app, if releases have packages for it.
    pub fn of_this_app() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => Some(Self::MacArm64),
            ("windows", "x86_64") => Some(Self::WindowsX64),
            ("windows", "aarch64") => Some(Self::WindowsArm64),
            ("linux", "x86_64") => Some(Self::LinuxX64),
            _ => None,
        }
    }
}

/// One file of a release. `target` stays text: an installed program has to read a later
/// release that has packages for systems it never heard of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub target: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

/// Unknown fields are accepted for the same reason. `format` changes only when an
/// installed program would misunderstand the release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    /// Only grows. This number decides what is newer, never the version text.
    pub build: i64,
    pub commit: String,
    /// What changed, in the owner's language, one line each.
    #[serde(default)]
    pub notes: Vec<String>,
    /// Apps before this build wait for the owner's click instead of replacing themselves while
    /// nobody looks, because the system will ask the owner something afterwards.
    #[serde(default)]
    pub asks_below: i64,
    /// Identity of the database schema that this server needs.
    pub database: String,
    pub packages: Vec<Package>,
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A plain name that is safe as one path component on every system.
fn is_file_name(name: &str) -> bool {
    (1..=120).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

impl Manifest {
    /// Read a manifest, but only after its signature was found right.
    pub fn open(bytes: &[u8], signature: &str, keys: &TrustedKeys) -> Result<Self> {
        if bytes.len() as u64 > MANIFEST_BYTES {
            return Err(Refused::Manifest("size"));
        }
        keys.check(bytes, signature)?;
        let manifest: Self =
            serde_json::from_slice(bytes).map_err(|_| Refused::Manifest("fields"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.format != 1 {
            return Err(Refused::Manifest("format"));
        }
        let parts: Vec<_> = self.version.split('.').collect();
        if parts.len() != 3
            || parts.iter().any(|part| {
                !(1..=4).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_digit())
            })
        {
            return Err(Refused::Manifest("version"));
        }
        if !(1..=65_535).contains(&self.build) {
            return Err(Refused::Manifest("build"));
        }
        if !is_hex(&self.commit, 40) || !is_hex(&self.database, 64) {
            return Err(Refused::Manifest("identity"));
        }
        if self.notes.len() > 20
            || self
                .notes
                .iter()
                .any(|note| note.chars().count() > 200 || note.chars().any(char::is_control))
        {
            return Err(Refused::Manifest("notes"));
        }
        for (index, package) in self.packages.iter().enumerate() {
            let earlier = &self.packages[..index];
            if !is_file_name(&package.target)
                || !is_file_name(&package.file)
                || package.file.eq_ignore_ascii_case(crate::MANIFEST_FILE)
                || package.file.eq_ignore_ascii_case(crate::SIGNATURE_FILE)
                || !is_hex(&package.sha256, 64)
                || !(1..=PACKAGE_BYTES).contains(&package.bytes)
                || earlier.iter().any(|other| {
                    other.target == package.target || other.file.eq_ignore_ascii_case(&package.file)
                })
            {
                return Err(Refused::Manifest("packages"));
            }
        }
        Ok(())
    }

    pub fn package(&self, target: Target) -> Option<&Package> {
        self.packages
            .iter()
            .find(|package| package.target == target.name())
    }
    /// The packages that apps fetch from the server.
    pub fn app_packages(&self) -> impl Iterator<Item = &Package> {
        self.packages
            .iter()
            .filter(|package| package.target != Target::Server.name())
    }
}

impl Package {
    pub fn describe(target: Target, path: &Path) -> Result<Self> {
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Refused::Manifest("packages"))?;
        let (bytes, sha256) = digest(File::open(path)?, PACKAGE_BYTES)?;
        Ok(Self {
            target: target.name().to_owned(),
            file: file.to_owned(),
            bytes,
            sha256,
        })
    }
    /// Whether this file is exactly the published one.
    pub fn verify(&self, path: &Path) -> Result<()> {
        let file = File::open(path)?;
        if file.metadata()?.len() != self.bytes {
            return Err(Refused::Size);
        }
        let (bytes, sha256) = digest(file, self.bytes)?;
        if bytes != self.bytes {
            return Err(Refused::Size);
        }
        if sha256 != self.sha256 {
            return Err(Refused::Content);
        }
        Ok(())
    }
}

fn digest(file: File, most: u64) -> Result<(u64, String)> {
    let mut reader = file.take(most + 1);
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    let mut bytes = 0;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        hash.update(&buffer[..read]);
    }
    if bytes > most {
        return Err(Refused::Size);
    }
    Ok((bytes, hex::encode(hash.finalize())))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Signer;

    pub(crate) fn sample(build: i64) -> Manifest {
        Manifest {
            format: 1,
            version: "0.00.12".into(),
            build,
            commit: "a".repeat(40),
            notes: vec!["자동 업데이트".into()],
            asks_below: 0,
            database: "b".repeat(64),
            packages: vec![Package {
                target: "mac-arm64".into(),
                file: "MuseLens-0.00.12.dmg".into(),
                bytes: 5,
                sha256: "c".repeat(64),
            }],
        }
    }

    fn opened(value: &serde_json::Value) -> Result<Manifest> {
        let signer = Signer::new();
        let bytes = serde_json::to_vec(value).unwrap();
        Manifest::open(
            &bytes,
            &signer.sign(&bytes),
            &TrustedKeys::from_hex(&[&signer.public_hex()]).unwrap(),
        )
    }

    #[test]
    fn a_later_release_with_more_fields_and_systems_is_still_read() {
        let mut value = serde_json::to_value(sample(161)).unwrap();
        value["channel"] = "steady".into();
        value["packages"].as_array_mut().unwrap().push(
            serde_json::json!({"target":"phone","file":"a.apk","bytes":1,"sha256":"d".repeat(64),"new":1}),
        );
        let manifest = opened(&value).unwrap();
        assert_eq!(manifest.package(Target::MacArm64).unwrap().bytes, 5);
        assert!(manifest.package(Target::Server).is_none());
        assert_eq!(manifest.app_packages().count(), 2);
    }

    #[test]
    fn every_field_that_a_program_acts_on_is_checked() {
        let good = serde_json::to_value(sample(161)).unwrap();
        opened(&good).unwrap();
        for (field, bad) in [
            ("format", serde_json::json!(2)),
            ("version", "1.2".into()),
            ("version", "1.+2.3".into()),
            ("build", 0.into()),
            ("build", 65_536.into()),
            ("commit", "main".into()),
            ("database", "B".repeat(64).into()),
            ("notes", serde_json::json!(["one\u{1b}[2J"])),
        ] {
            let mut value = good.clone();
            value[field] = bad;
            assert!(opened(&value).is_err(), "{field}");
        }
        for (field, bad) in [
            ("file", serde_json::json!("../escape")),
            ("file", "a/b".into()),
            ("file", "a\\b".into()),
            ("file", ".hidden".into()),
            ("file", "Manifest.json".into()),
            ("target", "../x".into()),
            ("bytes", 0.into()),
            ("bytes", (PACKAGE_BYTES + 1).into()),
            ("sha256", "c".into()),
        ] {
            let mut value = good.clone();
            value["packages"][0][field] = bad;
            assert!(opened(&value).is_err(), "{field}");
        }
        let mut twice = good.clone();
        let package = twice["packages"][0].clone();
        twice["packages"].as_array_mut().unwrap().push(package);
        assert!(opened(&twice).is_err());
    }

    #[test]
    fn a_file_must_have_the_published_size_and_content() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("package.bin");
        std::fs::write(&path, b"right").unwrap();
        let package = Package::describe(Target::Server, &path).unwrap();
        package.verify(&path).unwrap();
        std::fs::write(&path, b"wrong").unwrap();
        assert!(matches!(package.verify(&path), Err(Refused::Content)));
        std::fs::write(&path, b"right and more").unwrap();
        assert!(matches!(package.verify(&path), Err(Refused::Size)));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(package.verify(&path), Err(Refused::Read(_))));
    }
}
