//! May this server store photos in the archive?
use muselens_core::{Error, Result, photos::media::ArchiveStorage};
use muselens_postgres::{
    base::life::Standing,
    photos::worker::registry::{Away, WorkerRegistry},
};
use std::sync::Arc;
use uuid::Uuid;

/// The archive answers. It is used when it names this server, or can. It is not when it names
/// another one: this one waits then, until the owner decides.
pub(crate) async fn admit(
    registry: &WorkerRegistry,
    storage: &Arc<dyn ArchiveStorage>,
    archive: Uuid,
) -> Result<()> {
    let stopped = |_| Error::unavailable("Archive readiness worker stopped unexpectedly.");
    let look =
        |storage: Arc<dyn ArchiveStorage>| tokio::task::spawn_blocking(move || storage.owner());
    let owner = look(storage.clone()).await.map_err(stopped)??;
    let (life, mut standing) = registry.admit_archive(archive, owner).await?;
    if standing == Standing::Claims {
        let to = storage.clone();
        tokio::task::spawn_blocking(move || to.belongs_to(life.id))
            .await
            .map_err(stopped)??;
        tracing::info!(
            event = "archive_claimed",
            stage = "archive_availability",
            another = owner.is_some(),
            "The archive names this server now"
        );
        let owner = look(storage.clone()).await.map_err(stopped)??;
        (_, standing) = registry.admit_archive(archive, owner).await?;
    }
    if standing == Standing::Stores {
        return Ok(());
    }
    registry
        .mark_archive_unavailable(archive, Away::OfAnother)
        .await?;
    Err(Error::unavailable(
        "Another server stores its photos in this archive.",
    ))
}
