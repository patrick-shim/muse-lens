//! While the app runs: is there a newer release, and are all its bytes here?
use super::{Folder, install::rename, remove};
use crate::{
    base::error::{Error, Kind, Result, filesystem},
    server::api::ApiClient,
};
use muselens_release::{MANIFEST_FILE, Manifest, SIGNATURE_FILE, Target, TrustedKeys};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    path::Path,
};

/// A release that is ready to install.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub build: i64,
    pub version: String,
    pub notes: Vec<String>,
    /// The same in English.
    pub notes_en: Vec<String>,
    /// Only the owner's click installs it.
    pub asks: bool,
}

/// What a look found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// The server is still getting this version ready.
    Coming(String),
    Ready(Offer),
}

fn not_genuine(_: muselens_release::Refused) -> Error {
    Error::new(Kind::Validation)
}

/// The release that the server offers, when it is newer than `present` and has a package for
/// this system. Its bytes are in the folder and checked. A broken transfer goes on where it
/// ended. `fetching` hears the version before the bytes come.
pub async fn look(
    api: &ApiClient,
    folder: &Folder,
    keys: &TrustedKeys,
    present: i64,
    target: Option<Target>,
    fetching: impl FnOnce(&str),
) -> Result<Found> {
    let offer = folder.offer();
    let said = api.versions().await?;
    let offered = said.offered.filter(|offered| offered.build > present);
    let Some(offered) = offered else {
        remove(&offer).map_err(filesystem)?;
        let coming = said.coming.filter(|coming| coming.build > present);
        return Ok(coming.map_or(Found::Nothing, |coming| Found::Coming(coming.version)));
    };
    let manifest = Manifest::open(offered.manifest.as_bytes(), &offered.signature, keys)
        .map_err(not_genuine)?;
    // The number inside the signature counts, not the one beside it.
    let package = target.and_then(|target| manifest.package(target));
    let Some(package) = package.filter(|_| manifest.build > present) else {
        remove(&offer).map_err(filesystem)?;
        return Ok(Found::Nothing);
    };
    let known = fs::read(offer.join(MANIFEST_FILE)).ok();
    if known.as_deref() != Some(offered.manifest.as_bytes()) {
        remove(&offer).map_err(filesystem)?;
    }
    fs::create_dir_all(&offer).map_err(filesystem)?;
    // First, as it says what a part that is left there belongs to.
    fs::write(offer.join(MANIFEST_FILE), &offered.manifest).map_err(filesystem)?;
    fs::write(offer.join(SIGNATURE_FILE), &offered.signature).map_err(filesystem)?;
    let ready = offer.join(&package.file);
    if !ready.exists() {
        fetching(&manifest.version);
        let partial = offer.join("package.partial");
        fetch(api, manifest.build, &package.file, &partial, package.bytes).await?;
        if let Err(error) = package.verify(&partial) {
            // The next look begins with an empty file.
            remove(&partial).map_err(filesystem)?;
            return Err(not_genuine(error));
        }
        rename(&partial, &ready).map_err(filesystem)?;
    }
    Ok(Found::Ready(Offer {
        build: manifest.build,
        version: manifest.version,
        notes: manifest.notes,
        notes_en: manifest.notes_en,
        asks: present < manifest.asks_below,
    }))
}

async fn fetch(api: &ApiClient, build: i64, file: &str, partial: &Path, size: u64) -> Result<()> {
    let mut output = OpenOptions::new()
        .create(true)
        .append(true)
        .open(partial)
        .map_err(filesystem)?;
    let mut have = output.metadata().map_err(filesystem)?.len();
    if have > size {
        output.set_len(0).map_err(filesystem)?;
        have = 0;
    }
    if have < size {
        let path = format!("/api/v1/updates/{build}/{file}");
        api.download(&path, have, size, &mut output).await?;
    }
    output.sync_all().map_err(filesystem)
}
