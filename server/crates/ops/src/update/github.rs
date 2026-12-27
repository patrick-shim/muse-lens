//! Published releases of the repository. While that is private, an access key reads them. It
//! can read this one repository and nothing else, and stays in a private file on the host.
//! For a public repository there is no such file and none is needed.
use super::{Published, Releases};
use crate::{filesystem::read_private, process};
use async_trait::async_trait;
use muselens_core::{PRODUCT_REPOSITORY, contracts::updates::UpdateProblem};
use muselens_release::{MANIFEST_FILE, Package, SIGNATURE_FILE, manifest::MANIFEST_BYTES};
use serde::Deserialize;
use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const ADDRESS: &str = "https://api.github.com";

pub struct GitHub {
    pub address: String,
    /// Without this file GitHub is asked without a key.
    pub token_file: PathBuf,
    /// A private folder for answers.
    pub work: PathBuf,
}

#[derive(Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    id: u64,
    name: String,
}

type Answer<T> = std::result::Result<T, UpdateProblem>;

impl GitHub {
    /// Ask for `path` and keep the answer in `output`. Returns the HTTP status.
    async fn ask(&self, path: &str, accept: &str, output: &Path, most: u64) -> Answer<u16> {
        // Neither the key nor its header may show up among the running programs.
        let authorization = if self.token_file.exists() {
            let token = read_private(&self.token_file, 4096)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .map(|token| token.trim().to_owned())
                .filter(|token| !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic()))
                .ok_or(UpdateProblem::AccessRefused)?;
            format!("Authorization: Bearer {token}\n")
        } else {
            String::new()
        };
        let private = |_| UpdateProblem::NotFitting;
        fs::create_dir_all(&self.work).map_err(private)?;
        let headers = tempfile::Builder::new()
            .prefix("headers")
            .tempfile_in(&self.work)
            .map_err(private)?;
        fs::write(
            headers.path(),
            format!("{authorization}Accept: {accept}\nX-GitHub-Api-Version: 2022-11-28\n"),
        )
        .map_err(private)?;
        let mut arguments = process::arguments(&[
            "--silent",
            "--location",
            "--proto",
            if self.address.starts_with("https:") {
                "=https"
            } else {
                "=http"
            },
            "--connect-timeout",
            "15",
            "--speed-limit",
            "1000",
            "--speed-time",
            "60",
            "--user-agent",
            "muselens-updater",
            "--write-out",
            "%{http_code}",
            "--max-filesize",
            &most.to_string(),
            "--continue-at",
            "-",
        ]);
        let mut header = OsString::from("@");
        header.push(headers.path());
        arguments.extend([OsString::from("--header"), header]);
        arguments.extend([OsString::from("--output"), output.as_os_str().to_owned()]);
        arguments.push(format!("{}/{path}", self.address).into());
        let status = process::capture(OsStr::new("curl"), &arguments, Duration::from_secs(3600))
            .await
            .map_err(|_| UpdateProblem::Unreachable)?;
        std::str::from_utf8(&status)
            .ok()
            .and_then(|status| status.trim().parse().ok())
            .ok_or(UpdateProblem::Unreachable)
    }

    /// Without a key a refusal means too many questions from this address in one hour.
    fn refused(&self) -> UpdateProblem {
        if self.token_file.exists() {
            UpdateProblem::AccessRefused
        } else {
            UpdateProblem::Unreachable
        }
    }

    /// A small published file, fetched once. GitHub gives a changed file another number, and
    /// without a key it answers only sixty questions in an hour.
    async fn note(&self, asset: &Asset, most: u64) -> Answer<Vec<u8>> {
        let kept = self.work.join(format!("asset-{}", asset.id));
        if let Ok(bytes) = fs::read(&kept) {
            return Ok(bytes);
        }
        let path = format!("repos/{PRODUCT_REPOSITORY}/releases/assets/{}", asset.id);
        let bytes = self.small(&path, BYTES, most).await?;
        let bytes = bytes.ok_or(UpdateProblem::Unreachable)?;
        // One step, so a part of it is never taken for the whole.
        let partial = self.work.join("asset.partial");
        fs::write(&partial, &bytes)
            .and_then(|()| fs::rename(&partial, &kept))
            .map_err(|_| UpdateProblem::NotFitting)?;
        Ok(bytes)
    }

    async fn small(&self, path: &str, accept: &str, most: u64) -> Answer<Option<Vec<u8>>> {
        fs::create_dir_all(&self.work).map_err(|_| UpdateProblem::NotFitting)?;
        let answer = self.work.join("answer");
        let _ = fs::remove_file(&answer);
        let status = self.ask(path, accept, &answer, most).await?;
        match status {
            200 => fs::read(&answer)
                .map(Some)
                .map_err(|_| UpdateProblem::NotFitting),
            404 => Ok(None),
            401 | 403 => Err(self.refused()),
            _ => Err(UpdateProblem::Unreachable),
        }
    }

    async fn assets(&self) -> Answer<Option<Vec<Asset>>> {
        const JSON: &str = "application/vnd.github+json";
        let latest = format!("repos/{PRODUCT_REPOSITORY}/releases/latest");
        let Some(answer) = self.small(&latest, JSON, 1024 * 1024).await? else {
            // GitHub gives the same answer when there is no release and when the key does
            // not reach the repository.
            let repository = format!("repos/{PRODUCT_REPOSITORY}");
            return match self.small(&repository, JSON, 1024 * 1024).await? {
                Some(_) => Ok(None),
                None => Err(UpdateProblem::AccessRefused),
            };
        };
        let release: Release =
            serde_json::from_slice(&answer).map_err(|_| UpdateProblem::Unreachable)?;
        Ok((!release.draft && !release.prerelease).then_some(release.assets))
    }

    fn find<'a>(assets: &'a [Asset], name: &str) -> Option<&'a Asset> {
        assets.iter().find(|asset| asset.name == name)
    }
    /// Forget the files of releases that are not the latest any more.
    fn tidy(&self, present: &[&Asset]) {
        for entry in fs::read_dir(&self.work).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let number = name.strip_prefix("asset-").and_then(|n| n.parse().ok());
            if number.is_some_and(|number: u64| present.iter().all(|asset| asset.id != number)) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

const BYTES: &str = "application/octet-stream";

#[async_trait]
impl Releases for GitHub {
    async fn latest(&self) -> Answer<Option<Published>> {
        let Some(assets) = self.assets().await? else {
            return Ok(None);
        };
        let (Some(manifest), Some(signature)) = (
            Self::find(&assets, MANIFEST_FILE),
            Self::find(&assets, SIGNATURE_FILE),
        ) else {
            // A release from before automatic updates.
            return Ok(None);
        };
        self.tidy(&[manifest, signature]);
        Ok(Some(Published {
            manifest: self.note(manifest, MANIFEST_BYTES).await?,
            signature: String::from_utf8(self.note(signature, 1024).await?)
                .map_err(|_| UpdateProblem::NotGenuine)?,
        }))
    }

    async fn fetch(&self, package: &Package, path: &Path) -> Answer<()> {
        let assets = self.assets().await?.ok_or(UpdateProblem::Unreachable)?;
        let asset = Self::find(&assets, &package.file).ok_or(UpdateProblem::NotGenuine)?;
        let address = format!("repos/{PRODUCT_REPOSITORY}/releases/assets/{}", asset.id);
        if fs::metadata(path).is_ok_and(|part| part.len() >= package.bytes) {
            // Complete already, or wrong: the check that follows decides.
            return Ok(());
        }
        match self.ask(&address, BYTES, path, package.bytes).await? {
            200 | 206 => Ok(()),
            refusal => {
                // The body of a refusal must not become a part of the file.
                let _ = fs::remove_file(path);
                Err(match refusal {
                    401 | 403 => self.refused(),
                    404 => UpdateProblem::AccessRefused,
                    _ => UpdateProblem::Unreachable,
                })
            }
        }
    }
}
