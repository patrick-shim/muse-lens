//! Making backups and their copies, and what the log and the person hear of it.
use super::*;

/// What `backup` was asked to do. With nothing set it makes a full one that stays.
pub(super) struct Wish {
    pub(super) verify: Option<PathBuf>,
    pub(super) scheduled: bool,
    pub(super) before_change: bool,
    pub(super) before_update: bool,
    pub(super) rehearse: Option<Option<PathBuf>>,
}

fn tell_damaged(sets: &[String]) {
    if !sets.is_empty() {
        tracing::warn!(
            event = "backup_sets_damaged",
            damaged = sets.len(),
            "Scheduled sets are damaged here and were not copied"
        );
    }
}
/// What was left in place beside the new one.
fn tell_kept(made: &backup::MadeBackup) {
    if made.unverified_sets > 0 {
        tracing::warn!(
            event = "backup_sets_unverified",
            count = made.unverified_sets,
            "Older sets could not be verified and were kept"
        );
    }
    if made.uncleared_leftovers > 0 {
        tracing::warn!(
            event = "backup_leftovers_kept",
            count = made.uncleared_leftovers,
            "Remains of interrupted runs could not be removed"
        );
    }
    if !made.noted {
        tracing::warn!(
            event = "backup_not_noted",
            "The server cannot see when this backup was made"
        );
    }
}
/// The last step of a daily backup, once a month. The backup is there whatever comes of it, and
/// the server tells the owner when this does not work.
async fn rehearse_when_due(settings: &DeploymentSettings) {
    if !backup::rehearsal::is_due(settings) {
        return;
    }
    match backup::rehearsal::rehearse(settings, None).await {
        Ok(done) => tracing::info!(
            event = "backup_rehearsed",
            count = done.photos,
            duration_ms = done.seconds * 1000,
            "The backup was restored for a trial"
        ),
        Err(error) => {
            tracing::warn!(event="backup_not_rehearsed",error_type=%error.code,detail=%error.message,"The backup could not be restored for a trial")
        }
    }
}
pub(super) async fn make(settings: &DeploymentSettings, wish: Wish, out: &Out) -> Result<()> {
    let Wish {
        verify,
        scheduled,
        before_change,
        before_update,
        rehearse,
    } = wish;
    if let Some(path) = rehearse {
        let done = backup::rehearsal::rehearse(settings, path.as_deref()).await?;
        return named(out, "backup-rehearsed", &done);
    }
    let mut copied = None;
    let mut locked = None;
    let path = if let Some(path) = verify {
        backup::verify(settings, &path).await?
    } else if scheduled {
        if probes::stands_still(settings).await? {
            out.tell(&json!({"result": "backup-later"}), || {
                "backup-later The owner stopped all work.".into()
            });
            return Ok(());
        }
        let made = backup::create_scheduled(settings).await?;
        tell_kept(&made);
        // Its own step after the backup is whole and noted: it may take long or fail.
        if settings.backup_copy_directory.is_some() {
            let copy = backup::copies::carry(settings).await;
            copied = Some(copy.is_ok());
            match copy {
                Ok(done) => tell_damaged(&done.damaged),
                Err(error) => {
                    tracing::warn!(event="backup_not_copied",error_type=%error.code,detail=%error.message,"The backup is only in the first folder")
                }
            }
        } else {
            backup::copies::none_expected(settings);
        }
        rehearse_when_due(settings).await;
        locked = Some(made.locked);
        made.path
    } else if before_change {
        let made = backup::create_before_change(settings).await?;
        locked = Some(made.locked);
        made.path
    } else if before_update {
        let made = backup::create_before_update(settings).await?;
        tell_kept(&made);
        locked = Some(made.locked);
        made.path
    } else {
        let made = backup::create(settings).await?;
        locked = Some(made.locked);
        made.path
    };
    tracing::info!(
        event = "backup_made",
        copied,
        locked,
        "The backup is whole and checked"
    );
    let mut facts = json!({"result": "backup-ok", "path": path});
    if let Some(locked) = locked {
        facts["locked"] = locked.into();
    }
    if let Some(copied) = copied {
        facts["copied"] = copied.into();
    }
    out.tell(&facts, || format!("backup-ok {}", path.display()));
    Ok(())
}
pub(super) async fn copies(
    settings: &DeploymentSettings,
    mark: bool,
    now: bool,
    verify: bool,
    out: &Out,
) -> Result<()> {
    let copies = backup::copies::Copies::of(settings)?;
    if mark {
        let kind = copies.mark().await?;
        out.tell(
            &json!({"result": "backup-copies-marked", "kind": kind}),
            || format!("backup-copies-marked {kind}"),
        );
    } else if now {
        let done = backup::copies::carry(settings).await?;
        tell_damaged(&done.damaged);
        named(out, "backup-copies-ok", &done)?;
    } else if verify {
        let read = copies.read().await?;
        named(out, "backup-copies-read", &read)?;
        if !read.damaged.is_empty() {
            return Err(Error::conflict("Some copies are damaged."));
        }
    } else {
        named(out, "backup-copies", &copies.state().await?)?;
    }
    Ok(())
}
