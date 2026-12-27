//! Strict bootstrap and descriptor-owned private local filesystem operations.
use crate::{
    error::{Error, Kind, Result},
    platform::{Directory, FileStamp, KeyStore, Keys, PrivateDirectory, Stamp, absolute},
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bootstrap {
    pub bootstrap_version: u8,
    pub control_plane: ControlPlane,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControlPlane {
    pub api_url: String,
    pub agent_id: Uuid,
    pub token_file: PathBuf,
}
pub fn private_directory(path: &Path, create: bool) -> Result<()> {
    Directory::open(path, create)?.private()
}

fn split(path: &Path) -> Result<(Directory, &OsStr)> {
    absolute(path)?;
    let parent = path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?;
    let name = path
        .file_name()
        .ok_or_else(|| Error::new(Kind::Bootstrap))?;
    Ok((Directory::open(parent, false)?, name))
}

pub fn read_regular(path: &Path, maximum: usize, private: bool) -> Result<Vec<u8>> {
    let (directory, name) = split(path)?;
    read_held(&directory, name, maximum, private)
}
/// Reads a photo of the archive, which may be on a network share.
pub fn read_archive(path: &Path, maximum: usize) -> Result<Vec<u8>> {
    let parent = path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?;
    let name = path
        .file_name()
        .ok_or_else(|| Error::new(Kind::Bootstrap))?;
    let directory = Directory::open_archive(parent)?;
    read_held(&directory, name, maximum, false)
}
fn read_held(
    directory: &Directory,
    name: &OsStr,
    maximum: usize,
    private: bool,
) -> Result<Vec<u8>> {
    let mut file = directory.open_file(name, false, private)?;
    let before = FileStamp::of(&file)?;
    if before.length() == 0 || before.length() > maximum as u64 {
        return Err(Error::new(Kind::Bootstrap));
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(maximum as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(crate::error::filesystem)?;
    if bytes.len() as u64 != before.length() || before != FileStamp::of(&file)? {
        return Err(Error::new(Kind::Bootstrap));
    }
    // `open_file` has checked the protection of a private file.
    directory.verify_file(name, &file, false)?;
    Ok(bytes)
}

pub fn atomic_private(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let (directory, name) = split(path)?;
    directory.private()?;
    let temporary = OsString::from(format!(
        ".{}-{}.tmp",
        name.to_string_lossy(),
        Uuid::new_v4()
    ));
    let mut file = directory.create_file(&temporary)?;
    let result = (|| {
        file.write_all(bytes).map_err(crate::error::filesystem)?;
        file.sync_all().map_err(crate::error::filesystem)?;
        if replace && directory.exists(name)? {
            directory.open_file(name, false, true)?;
        }
        directory.rename_file(&temporary, &file, &directory, name, replace)?;
        directory.sync()
    })();
    // Remove only an owned, unpublished temporary file.
    if directory.verify_file(&temporary, &file, true).is_ok() {
        let _ = directory.remove_file(&temporary, &file);
    }
    result
}

pub fn load(path: &Path) -> Result<Bootstrap> {
    let bytes = read_regular(path, 65536, true)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| Error::new(Kind::Bootstrap))?;
    let raw: toml::Value = toml::from_str(text).map_err(|_| Error::new(Kind::Bootstrap))?;
    let mut b: Bootstrap = toml::from_str(text).map_err(|_| Error::new(Kind::Bootstrap))?;
    if b.bootstrap_version != 1
        || raw["control_plane"]["agent_id"].as_str() != Some(&b.control_plane.agent_id.to_string())
    {
        return Err(Error::new(Kind::Bootstrap));
    }
    b.control_plane.api_url = crate::server_address::parse(&b.control_plane.api_url)?;
    if !b.control_plane.token_file.is_absolute() {
        b.control_plane.token_file = path
            .parent()
            .ok_or_else(|| Error::new(Kind::Bootstrap))?
            .join(&b.control_plane.token_file);
    }
    absolute(&b.control_plane.token_file)?;
    Ok(b)
}
pub fn token(b: &Bootstrap) -> Result<String> {
    let protected = read_regular(&b.control_plane.token_file, Keys::MAXIMUM, true)?;
    let bytes = Keys::reveal(protected)?;
    let token = std::str::from_utf8(&bytes)
        .map_err(|_| Error::new(Kind::Bootstrap))?
        .trim()
        .to_owned();
    if scrapper_core::security::parse_agent_token(&token)
        .map_err(|_| Error::new(Kind::Bootstrap))?
        != b.control_plane.agent_id
    {
        return Err(Error::new(Kind::Bootstrap));
    }
    Ok(token)
}
/// Stores the server key in the form that this system protects.
pub fn write_token(path: &Path, token: &str) -> Result<()> {
    let protected = Keys::protect(token.as_bytes())?;
    atomic_private(path, &protected, false)
}

pub fn remove_private(path: &Path) -> Result<()> {
    let (directory, name) = split(path)?;
    directory.remove(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// An app that is already connected keeps its server through every update.
    #[test]
    fn an_enrolled_computer_keeps_the_address_in_its_file() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().canonicalize().unwrap().join("client");
        private_directory(&folder, true).unwrap();
        let load_with = |name: &str, address: &str| {
            let path = folder.join(name);
            let text = format!(
                "bootstrap_version = 1\n\n[control_plane]\napi_url = \"{address}\"\nagent_id = \"{}\"\ntoken_file = \"agent.token\"\n",
                Uuid::new_v4()
            );
            atomic_private(&path, text.as_bytes(), false).unwrap();
            load(&path)
        };
        for (name, address) in [
            ("a", "http://10.1.2.3:8081"),
            ("b", "http://10.1.2.3:8081/"),
        ] {
            let kept = load_with(name, address).unwrap().control_plane;
            assert_eq!(kept.api_url, "http://10.1.2.3:8081");
            assert_eq!(kept.token_file, folder.join("agent.token"));
        }
        assert!(load_with("c", "http://photos.example.com").is_err());
    }
}
