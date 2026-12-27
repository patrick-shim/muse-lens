//! What the server does for updates: it stops handing out work so that the updater on the
//! host can replace it, hands the published packages to the apps, and brings the owner's
//! answer to the updater. It never installs anything itself.
use crate::{HttpError, HttpResult};
use axum::{
    body::Body,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::stream;
use muselens_core::{
    Error, PRODUCT_BUILD, PRODUCT_VERSION, Result,
    contracts::updates::{
        AppUpdates, CAPABILITY, SERVER_UPDATING, ServerUpdate, UpdateState, UpdateStatus,
    },
};
use muselens_release::Shelf;
use serde_json::Value;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

/// Bytes read from the disk at once.
const PIECE: usize = 256 * 1024;

/// Without a folder there is no updater, and everything behaves as if none was published.
#[derive(Clone, Default)]
pub struct Updates(Option<Shelf>);

impl Updates {
    pub fn new(folder: Option<&Path>) -> Self {
        Self(folder.map(Shelf::new))
    }
    fn living(&self) -> Option<UpdateStatus> {
        let status = self.0.as_ref()?.status()?;
        status.alive(&chrono::Utc::now().into()).then_some(status)
    }
    fn holds_work(&self) -> bool {
        self.living()
            .is_some_and(|status| status.holds_work(&chrono::Utc::now().into()))
    }

    /// Refuse a job to an app that knows how to wait for the update. An older app would
    /// take the refusal for a failure, so it gets its job and the update waits.
    pub(crate) fn admit_job(&self, capabilities: &Value) -> Result<()> {
        let knows = capabilities[CAPABILITY]
            .as_array()
            .is_some_and(|versions| versions.iter().any(|version| version.as_u64() == Some(1)));
        if knows && self.holds_work() {
            return Err(Error::lease(
                SERVER_UPDATING,
                "The server is about to be updated. Work goes on afterwards.",
            ));
        }
        Ok(())
    }
    /// Every app tries a caption again later when it does not get it.
    pub(crate) fn admits_captions(&self) -> bool {
        !self.holds_work()
    }

    pub(crate) fn for_apps(&self) -> AppUpdates {
        AppUpdates {
            make_way: self.holds_work(),
            offered: self.0.as_ref().and_then(Shelf::offered),
        }
    }
    /// A package, or the rest of one after `Range: bytes=N-`.
    pub(crate) async fn package(
        &self,
        build: i64,
        file: &str,
        headers: &HeaderMap,
    ) -> HttpResult<Response> {
        let missing = || Error::not_found("This package is not offered.");
        let shelf = self.0.as_ref().ok_or_else(missing)?;
        let (file, size) = shelf.package(build, file).ok_or_else(missing)?;
        let from = match headers.get(header::RANGE) {
            None => 0,
            Some(range) => range
                .to_str()
                .ok()
                .and_then(|range| range.strip_prefix("bytes=")?.strip_suffix('-'))
                .and_then(|from| from.parse::<u64>().ok())
                .filter(|from| *from < size)
                .ok_or_else(|| {
                    HttpError::protocol(
                        StatusCode::RANGE_NOT_SATISFIABLE,
                        "invalid_range",
                        "The package has no such part.",
                    )
                })?,
        };
        let failed = |_| Error::unavailable("The package could not be read.");
        let mut file = tokio::fs::File::from_std(file);
        file.seek(std::io::SeekFrom::Start(from))
            .await
            .map_err(failed)?;
        let pieces = stream::try_unfold(file, |mut file| async move {
            let mut piece = vec![0; PIECE];
            let read = file.read(&mut piece).await?;
            piece.truncate(read);
            Ok::<_, std::io::Error>((read > 0).then(|| (Bytes::from(piece), file)))
        });
        let mut response = Body::from_stream(pieces).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_LENGTH, (size - from).into());
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("application/octet-stream"),
        );
        if from > 0 {
            let range = format!("bytes {from}-{}/{size}", size - 1);
            headers.insert(
                header::CONTENT_RANGE,
                range.parse().map_err(|_| Error::internal("Range."))?,
            );
            *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        }
        Ok(response)
    }

    pub(crate) fn for_owner(&self) -> ServerUpdate {
        let status = self.living();
        let about_next = |status: &UpdateStatus| {
            status.problem_build.is_none()
                || status.problem_build == status.next.as_ref().map(|next| next.build)
        };
        ServerUpdate {
            version: PRODUCT_VERSION.to_owned(),
            build: PRODUCT_BUILD,
            automatic: status.is_some(),
            checked_at: status.as_ref().and_then(|status| status.checked_at.clone()),
            state: status.as_ref().map(|status| status.state),
            problem: status
                .as_ref()
                .filter(|status| about_next(status))
                .and_then(|status| status.problem),
            next: status.and_then(|status| status.next),
        }
    }
    /// Agree to a database change, or to another try. Only to the release that the updater
    /// shows now.
    pub(crate) fn agree(&self, build: i64) -> Result<()> {
        let (Some(shelf), Some(status)) = (&self.0, self.living()) else {
            return Err(Error::conflict("No updater is running."));
        };
        let shown = status.next.is_some_and(|next| next.build == build);
        if !shown
            || !matches!(
                status.state,
                UpdateState::WaitingForOwner | UpdateState::UpToDate
            )
        {
            return Err(Error::conflict("Another release is shown now."));
        }
        shelf
            .agree(build)
            .map_err(|_| Error::unavailable("The answer could not be written."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use muselens_release::{MANIFEST_FILE, Manifest, Package, SIGNATURE_FILE, Target};
    use serde_json::json;

    fn told(folder: &Path, seconds_ago: i64, state: UpdateState, apps: Option<i64>) -> Updates {
        let shelf = Shelf::new(folder);
        shelf.prepare().unwrap();
        let seen = chrono::Utc::now() - chrono::Duration::seconds(seconds_ago);
        shelf
            .tell(
                &serde_json::from_value(json!({
                    "seen_at":seen,"state":state,"apps":apps,"problem_build":162,
                    "problem":"went_back",
                    "next":{"version":"0.00.13","build":162,"notes":[],"changes_database":true}
                }))
                .unwrap(),
            )
            .unwrap();
        Updates::new(Some(folder))
    }

    #[test]
    fn work_is_held_back_only_for_a_living_updater_and_from_apps_that_wait() {
        let folder = tempfile::tempdir().unwrap();
        let (new, old) = (json!({CAPABILITY:[1]}), json!({"pace_contracts":[1]}));
        let none = Updates::default();
        assert!(none.admit_job(&new).is_ok() && none.admits_captions());
        assert_eq!(
            none.for_apps(),
            AppUpdates {
                make_way: false,
                offered: None
            }
        );
        for (ago, state, held) in [
            (0, UpdateState::WaitingForWork, true),
            (600, UpdateState::Installing, true),
            (3600, UpdateState::WaitingForWork, false),
            (0, UpdateState::WaitingForOwner, false),
            (0, UpdateState::UpToDate, false),
        ] {
            let updates = told(folder.path(), ago, state, None);
            assert_eq!(updates.admit_job(&new).is_err(), held, "{state:?} {ago}");
            assert_eq!(updates.admits_captions(), !held);
            assert_eq!(updates.for_apps().make_way, held);
            assert!(updates.admit_job(&old).is_ok());
        }
        let updates = told(folder.path(), 0, UpdateState::WaitingForWork, None);
        assert_eq!(updates.admit_job(&new).unwrap_err().code, SERVER_UPDATING);
    }

    #[test]
    fn the_owner_agrees_only_to_what_is_shown() {
        let folder = tempfile::tempdir().unwrap();
        assert!(!Updates::default().for_owner().automatic);
        assert!(Updates::default().agree(162).is_err());
        let updates = told(folder.path(), 0, UpdateState::WaitingForOwner, None);
        let seen = updates.for_owner();
        assert!(seen.automatic && seen.problem.is_some());
        assert_eq!(seen.next.unwrap().build, 162);
        assert!(updates.agree(163).is_err());
        updates.agree(162).unwrap();
        assert_eq!(Shelf::new(folder.path()).agreed(), Some(162));
        for (ago, state) in [
            (3600, UpdateState::WaitingForOwner),
            (0, UpdateState::Installing),
        ] {
            assert!(told(folder.path(), ago, state, None).agree(162).is_err());
        }
    }

    #[tokio::test]
    async fn a_package_is_sent_whole_or_from_a_byte_on() {
        let folder = tempfile::tempdir().unwrap();
        let updates = told(folder.path(), 0, UpdateState::UpToDate, Some(161));
        let shop = folder.path().join("shared/apps/161");
        std::fs::create_dir_all(&shop).unwrap();
        let content: Vec<u8> = (0..700_000_u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(shop.join("MuseLens.dmg"), &content).unwrap();
        let manifest = Manifest {
            format: 1,
            version: "0.00.12".into(),
            build: 161,
            commit: "1".repeat(40),
            notes: Vec::new(),
            asks_below: 0,
            database: "2".repeat(64),
            packages: vec![
                Package::describe(Target::MacArm64, &shop.join("MuseLens.dmg")).unwrap(),
            ],
        };
        std::fs::write(
            shop.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(shop.join(SIGNATURE_FILE), "signed").unwrap();
        assert_eq!(updates.for_apps().offered.unwrap().build, 161);

        let range = |text: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::RANGE, text.parse().unwrap());
            headers
        };
        for (headers, from, status) in [
            (HeaderMap::new(), 0, 200),
            (range("bytes=0-"), 0, 200),
            (range("bytes=600000-"), 600_000, 206),
        ] {
            let response = updates
                .package(161, "MuseLens.dmg", &headers)
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), status);
            assert_eq!(
                response.headers()[header::CONTENT_LENGTH],
                (content.len() - from).to_string()
            );
            let body = to_bytes(response.into_body(), content.len()).await.unwrap();
            assert!(body == content[from..]);
        }
        for text in ["bytes=700000-", "bytes=1-5", "bytes=-5", "items=1-"] {
            let refused = updates.package(161, "MuseLens.dmg", &range(text)).await;
            assert_eq!(
                refused.unwrap_err().status,
                StatusCode::RANGE_NOT_SATISFIABLE
            );
        }
        let missing = updates.package(161, "server.tar", &HeaderMap::new()).await;
        assert_eq!(missing.unwrap_err().status, StatusCode::NOT_FOUND);
    }
}
