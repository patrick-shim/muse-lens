//! `muselens-ops archive-owner`: which server stores photos on the NAS, and changing that.
use crate::{base::config::DeploymentSettings, readiness::probes};
use muselens_core::{Error, Result, photos::media::ArchiveStorage};
use muselens_media::storage::FilesystemArchive;
use muselens_postgres::base::{connection::DatabaseRole, life};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    ThisServer,
    AnotherServer,
    /// The server takes it at its next look, within a minute while it runs.
    ThisServerSoon,
    Nobody,
}
impl Owner {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ThisServer => "this-server",
            Self::AnotherServer => "another-server",
            Self::ThisServerSoon => "this-server-soon",
            Self::Nobody => "nobody",
        }
    }
}

pub async fn owner(settings: &DeploymentSettings, take: bool) -> Result<Owner> {
    let files = FilesystemArchive {
        staging_root: settings.archive_path.clone(),
        archive_root: settings.archive_path.clone(),
        archive_uuid: settings.archive_uuid,
        // On this computer it may be a plain folder. One whose NAS is away has no sentinel.
        require_mount: false,
    };
    let named = tokio::task::spawn_blocking(move || files.owner())
        .await
        .map_err(|_| Error::unavailable("The photo folder could not be read."))??;
    let pool = probes::pool(settings, DatabaseRole::Runtime).await?;
    let mine = async {
        let mut connection = pool
            .acquire()
            .await
            .map_err(|_| Error::unavailable("The database does not answer."))?;
        let mine = life::life(&mut connection, "operator").await?;
        if !take || named == Some(mine.id) {
            return Ok(mine);
        }
        life::claims(&mut connection, true, "operator").await?;
        Ok(life::Life {
            claims: true,
            ..mine
        })
    }
    .await;
    pool.close().await;
    let mine = mine?;
    Ok(match named {
        Some(named) if named == mine.id => Owner::ThisServer,
        _ if mine.claims => Owner::ThisServerSoon,
        Some(_) => Owner::AnotherServer,
        None => Owner::Nobody,
    })
}
