//! The signed description of one release.
use crate::{Refused, Result, TrustedKeys};
use muselens_core::base::contract::{Contract, behind};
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
    /// The one setup of Windows, which holds the app for x64 and for ARM. Its name is from the
    /// time when it held only the first, and installed apps look for it by that name.
    WindowsX64,
    LinuxX64,
    Server,
}

impl Target {
    pub const ALL: [Self; 4] = [
        Self::MacArm64,
        Self::WindowsX64,
        Self::LinuxX64,
        Self::Server,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::MacArm64 => "mac-arm64",
            Self::WindowsX64 => "windows-x64",
            Self::LinuxX64 => "linux-x64",
            Self::Server => "server-linux-x64",
        }
    }
    /// As a computer names its system when it asks to be connected.
    pub const fn os_name(self) -> &'static str {
        match self {
            Self::MacArm64 => "macos",
            Self::WindowsX64 => "windows",
            Self::LinuxX64 | Self::Server => "linux",
        }
    }
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.name() == name)
    }
    /// The system of the running app, if releases have packages for it.
    pub fn of_this_app() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => Some(Self::MacArm64),
            ("windows", "x86_64" | "aarch64") => Some(Self::WindowsX64),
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

/// The server of a release. The app and the server are raised apart from each other, so a
/// release may hold one that was out before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerPart {
    pub version: String,
    pub build: i64,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes_en: Vec<String>,
    #[serde(default)]
    pub contract: Contract,
}

/// `version`, `build`, `notes`, `asks_below` and `contract` are those of the app. Unknown
/// fields are accepted, so that installed programs can read later releases. `format` changes
/// only when one would misunderstand the release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    /// Only grows. This number decides what is newer, never the version text.
    pub build: i64,
    pub commit: String,
    /// What changed, in Korean, one line each.
    #[serde(default)]
    pub notes: Vec<String>,
    /// The same in English. Nothing from before 0.00.74.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes_en: Vec<String>,
    /// Apps before this build wait for the owner's click instead of replacing themselves while
    /// nobody looks, because the system will ask the owner something afterwards.
    #[serde(default)]
    pub asks_below: i64,
    /// Identity of the database schema that this server needs.
    pub database: String,
    #[serde(default)]
    pub contract: Contract,
    /// Left out until 0.00.14, when the server had the version of the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerPart>,
    pub packages: Vec<Package>,
}

fn check_version(version: &str, build: i64, notes: [&[String]; 2]) -> Result<()> {
    let parts: Vec<_> = version.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|part| !(1..=4).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(Refused::Manifest("version"));
    }
    if !(1..=65_535).contains(&build) {
        return Err(Refused::Manifest("build"));
    }
    let fits = |note: &String| note.chars().count() <= 200 && !note.chars().any(char::is_control);
    if notes
        .iter()
        .any(|notes| notes.len() > 20 || !notes.iter().all(fits))
    {
        return Err(Refused::Manifest("notes"));
    }
    Ok(())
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
        check_version(&self.version, self.build, [&self.notes, &self.notes_en])?;
        let server = self.server();
        check_version(
            &server.version,
            server.build,
            [&server.notes, &server.notes_en],
        )?;
        // An app and a server of one release always work together.
        if behind(self.contract, server.contract).is_some() {
            return Err(Refused::Manifest("contract"));
        }
        if !is_hex(&self.commit, 40) || !is_hex(&self.database, 64) {
            return Err(Refused::Manifest("identity"));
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

    pub fn server(&self) -> ServerPart {
        self.server.clone().unwrap_or_else(|| ServerPart {
            version: self.version.clone(),
            build: self.build,
            notes: self.notes.clone(),
            notes_en: self.notes_en.clone(),
            contract: self.contract,
        })
    }
    /// Take over what `previous` told about a side that this release does not raise. Its files
    /// have to be the very same, because installed programs never fetch them again.
    pub fn keep_unraised(&mut self, previous: &Self) -> Result<()> {
        let (server, before) = (self.server(), previous.server());
        if self.build < previous.build
            || server.build < before.build
            || self.number() <= previous.number()
        {
            return Err(Refused::Manifest("build"));
        }
        if self.build == previous.build {
            if !self.app_packages().eq(previous.app_packages()) {
                return Err(Refused::Manifest("packages"));
            }
            self.version.clone_from(&previous.version);
            self.notes.clone_from(&previous.notes);
            self.notes_en.clone_from(&previous.notes_en);
            self.asks_below = previous.asks_below;
            self.contract = previous.contract;
        }
        if server.build == before.build {
            if self.package(Target::Server) != previous.package(Target::Server) {
                return Err(Refused::Manifest("packages"));
            }
            self.database.clone_from(&previous.database);
            self.server = Some(before);
        }
        Ok(())
    }
    /// Grows with every release, whichever side it raises.
    pub fn number(&self) -> i64 {
        self.build.max(self.server().build)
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
            notes_en: vec!["Updates by itself".into()],
            asks_below: 0,
            database: "b".repeat(64),
            contract: Contract::default(),
            server: None,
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
            ("notes_en", serde_json::json!(["one\u{1b}[2J"])),
            ("server", serde_json::json!({"version":"0.00.13","build":0})),
            ("server", serde_json::json!({"version":"13","build":162})),
            // The server gave up what this app speaks, or does not know it yet.
            (
                "server",
                serde_json::json!({"version":"0.00.13","build":162,"contract":{"number":2,"accepts_from":2}}),
            ),
            ("contract", serde_json::json!({"number":1,"accepts_from":2})),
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
    fn the_server_has_the_version_of_the_app_unless_it_tells_its_own() {
        let mut manifest = sample(164);
        assert_eq!((manifest.server().build, manifest.number()), (164, 164));
        manifest.server = Some(ServerPart {
            version: "0.00.13".into(),
            build: 166,
            ..manifest.server()
        });
        let read = opened(&serde_json::to_value(&manifest).unwrap()).unwrap();
        assert_eq!(
            (read.build, read.server().build, read.number()),
            (164, 166, 166)
        );
    }

    #[test]
    fn a_side_that_is_not_raised_stays_as_it_was() {
        let package = |target: Target, sha: &str| Package {
            target: target.name().into(),
            file: format!("{}.bin", target.name()),
            bytes: 5,
            sha256: sha.repeat(64),
        };
        let mut previous = sample(164);
        previous.packages = vec![package(Target::Server, "1"), package(Target::MacArm64, "2")];
        let next = |app: i64, server: i64, packages: Vec<Package>| {
            let mut next = sample(app);
            next.version = "9.00.00".into();
            next.database = "c".repeat(64);
            next.server = Some(ServerPart {
                version: "8.00.00".into(),
                build: server,
                notes: vec![],
                notes_en: vec![],
                contract: Contract {
                    number: 2,
                    accepts_from: 1,
                },
            });
            next.packages = packages;
            next.keep_unraised(&previous).map(|()| next)
        };
        let raised = |target| package(target, "3");
        let [server, app] = [previous.packages[0].clone(), previous.packages[1].clone()];

        let only_server = next(164, 165, vec![raised(Target::Server), app.clone()]).unwrap();
        assert_eq!(only_server.version, previous.version);
        assert_eq!(only_server.server().version, "8.00.00");
        assert_eq!(only_server.database, "c".repeat(64));
        // What the unraised server really speaks and needs, not what the source says now.
        let only_app = next(165, 164, vec![server.clone(), raised(Target::MacArm64)]).unwrap();
        assert_eq!(only_app.version, "9.00.00");
        assert_eq!(only_app.server(), previous.server());
        assert_eq!(only_app.database, previous.database);
        for (app_build, server_build, packages) in [
            (164, 164, vec![server.clone(), app.clone()]),
            (163, 165, vec![raised(Target::Server), app.clone()]),
            (165, 163, vec![server.clone(), raised(Target::MacArm64)]),
            (
                164,
                165,
                vec![raised(Target::Server), raised(Target::MacArm64)],
            ),
            (
                165,
                164,
                vec![raised(Target::Server), raised(Target::MacArm64)],
            ),
        ] {
            assert!(next(app_build, server_build, packages).is_err());
        }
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
